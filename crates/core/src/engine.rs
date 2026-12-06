//! Engine: wires capture, pacing, encoding, ring buffer, file writing and the
//! recorder state machine together. All OS access goes through `platform` traits.
use crate::frame::BgraFrame;
use crate::h264::EncodedSample;
use crate::matcher::{match_window, MatchResult};
use crate::notices::Notice;
use crate::platform::{
    CaptureEvent, CaptureSource, CaptureTarget, EncoderParams, FileSink, Notifier,
    PermissionDenied, VideoEncoder, WindowSystem,
};
use crate::recorder::{Input, NoticeKind, Output, RecState, Recorder};
use crate::settings::{PresetId, PresetTarget, Settings};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

mod file;
mod pipeline;

use file::FileSlot;
use pipeline::Pipeline;

/// Extra engine time after `Stop + M` before a tail that gets no samples is ended anyway.
const TAIL_GRACE: Duration = Duration::from_secs(2);
/// Cadence of the window liveness / minimized checks.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug)]
pub enum Command {
    Start,
    Stop,
    NextPreset,
    SettingsChanged(Settings),
    WindowsChanged,
    /// Sent by the capture sink when a frame was put into the empty frame
    /// slot; the engine takes the newest frame from the slot.
    FrameReady {
        generation: u64,
    },
    /// Sent by the capture sink; `generation` identifies the capture that produced it.
    Capture {
        generation: u64,
        event: CaptureEvent,
    },
    Shutdown,
}

pub type CaptureFactory = Box<dyn Fn() -> Box<dyn CaptureSource> + Send>;
pub type EncoderFactory =
    Box<dyn Fn(&EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>> + Send>;

pub struct EngineDeps {
    pub capture: CaptureFactory,
    pub encoder: EncoderFactory,
    pub windows: Arc<dyn WindowSystem>,
    pub notifier: Arc<dyn Notifier>,
    pub files: Box<dyn FileSink + Send>,
    pub now_local: Box<dyn Fn() -> chrono::NaiveDateTime + Send>,
    /// Called on every [`RecState`] change (tray).
    pub on_state: Box<dyn Fn(RecState) + Send>,
    /// Called when the engine itself changed the settings (active preset), to persist them.
    pub on_settings: Box<dyn Fn(&Settings) + Send>,
}

#[derive(Default)]
struct WindowPoll {
    last: Option<Duration>,
    minimized: bool,
}

pub struct Engine {
    deps: EngineDeps,
    settings: Settings,
    tx: Sender<Command>,
    recorder: Recorder,
    target: Option<CaptureTarget>,
    pipeline: Option<Pipeline>,
    file: FileSlot,
    poll: WindowPoll,
    now: Duration,
    reported_state: RecState,
    queue: VecDeque<Input>,
    feeding: bool,
    /// Generation of the most recently started capture.
    generation: u64,
    /// Engine time after which a tail without samples is ended anyway.
    tail_deadline: Option<Duration>,
    /// Suppresses the PresetFound notice of a rebind to the same target.
    quiet_found: bool,
    /// EncoderUnavailable was shown and no encoder has been created since.
    encoder_warned: bool,
    /// CapturePermissionNeeded was shown and no capture has started since.
    permission_notified: bool,
    /// The capture was refused for lack of permission while feeding the
    /// current batch: its "found" and "lost" notices are not shown, since the
    /// permission notice says what is wrong.
    permission_denied_now: bool,
    /// CapturePermissionNeeded was shown in the current batch.
    permission_shown_now: bool,
}

fn secs(s: u32) -> Duration {
    Duration::from_secs(s as u64)
}

fn recorder_for(s: &Settings) -> Recorder {
    Recorder::new(secs(s.pre_roll_secs), secs(s.post_roll_secs))
}

impl Engine {
    /// Creates the engine and activates the active preset. `tx` is the engine's
    /// own command channel; capture callbacks send `Command::Capture` through it.
    pub fn new(deps: EngineDeps, settings: Settings, tx: Sender<Command>) -> Self {
        let recorder = recorder_for(&settings);
        let state = recorder.state();
        (deps.on_state)(state);
        let mut e = Engine {
            deps,
            settings,
            tx,
            recorder,
            target: None,
            pipeline: None,
            file: FileSlot::Idle,
            poll: WindowPoll::default(),
            now: Duration::ZERO,
            reported_state: state,
            queue: VecDeque::new(),
            feeding: false,
            generation: 0,
            tail_deadline: None,
            quiet_found: false,
            encoder_warned: false,
            permission_notified: false,
            permission_denied_now: false,
            permission_shown_now: false,
        };
        e.activate();
        e
    }

    pub fn state(&self) -> RecState {
        self.recorder.state()
    }

    pub fn handle(&mut self, c: Command, now: Duration) {
        self.now = now;
        match c {
            Command::Start => {
                if self.settings.active().is_none() {
                    self.notify(Notice::NoPresets);
                } else {
                    self.feed(Input::StartPressed {
                        now: self.pts_now(),
                    });
                }
            }
            Command::Stop => {
                self.feed(Input::StopPressed {
                    now: self.pts_now(),
                });
                if matches!(self.state(), RecState::Tail { .. }) {
                    let m = secs(self.settings.post_roll_secs);
                    self.tail_deadline = Some(now + m + TAIL_GRACE);
                }
            }
            Command::NextPreset => {
                if self.settings.presets.is_empty() {
                    self.notify(Notice::NoPresets);
                } else {
                    self.feed(Input::NextPresetPressed);
                }
            }
            Command::SettingsChanged(s) => self.apply_settings(s),
            Command::WindowsChanged => self.windows_changed(),
            Command::FrameReady { generation } => {
                if !self.is_current(generation) {
                    return; // from a stopped or restarted capture
                }
                if let Some(f) = self.pipeline.as_ref().and_then(Pipeline::take_frame) {
                    self.on_frame(f);
                }
            }
            Command::Capture { generation, event } => {
                if !self.is_current(generation) {
                    return; // from a stopped or restarted capture
                }
                match event {
                    CaptureEvent::Frame(f) => self.on_frame(f),
                    CaptureEvent::Closed => self.lose_target(),
                }
            }
            Command::Shutdown => self.shutdown(),
        }
    }

    fn is_current(&self, generation: u64) -> bool {
        self.pipeline.as_ref().map(|p| p.generation) == Some(generation)
    }

    pub fn tick(&mut self, now: Duration) {
        self.now = now;
        self.poll_window();
        self.check_tail_deadline();
        let Some(p) = self.pipeline.as_mut() else {
            return;
        };
        let generation = p.generation;
        let (samples, err) = p.tick(now);
        for s in samples {
            if self.pipeline.as_ref().map(|p| p.generation) != Some(generation) {
                return; // pipeline stopped/restarted by this batch (e.g. tail end)
            }
            self.on_sample(s);
        }
        if let Some(e) = err {
            if self.pipeline.as_ref().map(|p| p.generation) == Some(generation) {
                self.encoder_failed(e);
            }
        }
        self.check_resize();
    }

    /// How long the engine thread may wait for commands before the next `tick`:
    /// until the next paced frame is due, at most one frame period; without a
    /// running capture only the window checks are due, every [`POLL_INTERVAL`].
    pub fn wait_time(&self, now: Duration) -> Duration {
        let Some(p) = self.pipeline.as_ref() else {
            return POLL_INTERVAL;
        };
        let period = Duration::from_secs(1) / self.settings.fps.max(1);
        match p.next_due() {
            Some(due) => due.saturating_sub(now).min(period),
            None => period,
        }
    }

    fn pts_now(&self) -> Duration {
        self.pipeline
            .as_ref()
            .map_or(Duration::ZERO, Pipeline::pts_now)
    }

    fn preset_name(&self) -> String {
        self.settings
            .active()
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }

    fn notify(&self, n: Notice) {
        self.deps.notifier.notify(&n);
    }

    /// Feeds the recorder and applies its outputs. Inputs raised while applying
    /// outputs are queued and handled after the current batch.
    fn feed(&mut self, i: Input) {
        self.queue.push_back(i);
        if self.feeding {
            return;
        }
        self.feeding = true;
        while let Some(i) = self.queue.pop_front() {
            for o in self.recorder.handle(i) {
                self.apply(o);
            }
        }
        self.feeding = false;
        self.permission_denied_now = false;
        self.permission_shown_now = false;
        self.report_state();
    }

    fn report_state(&mut self) {
        let s = self.recorder.state();
        if s != self.reported_state {
            self.reported_state = s;
            (self.deps.on_state)(s);
        }
    }

    fn apply(&mut self, o: Output) {
        match o {
            Output::StartPipeline => self.start_pipeline(),
            Output::StopPipeline => self.stop_pipeline(),
            Output::RestartPipeline => {
                self.stop_pipeline();
                self.start_pipeline();
            }
            Output::BeginFile => {
                self.file = FileSlot::Wanted {
                    preset: self.preset_name(),
                    started: (self.deps.now_local)(),
                };
                if let Some(p) = self.pipeline.as_mut() {
                    p.request_keyframe();
                }
            }
            Output::EndFile => self.end_file(Notice::Saved),
            Output::RetrySearch => self.retry_search(),
            Output::SwitchToNextPreset => self.switch_preset(),
            Output::Notify(k) => {
                let n = match k {
                    NoticeKind::PresetFound | NoticeKind::WindowClosed
                        if self.permission_denied_now =>
                    {
                        return
                    }
                    NoticeKind::PresetFound if self.quiet_found => return,
                    NoticeKind::PresetFound => Notice::PresetFound(self.preset_name()),
                    NoticeKind::SwitchBlocked => Notice::SwitchBlocked,
                    NoticeKind::Minimized => Notice::Minimized,
                    NoticeKind::WindowClosed => match self.settings.active().map(|p| &p.target) {
                        Some(PresetTarget::Window { .. }) | None => {
                            Notice::WindowClosed(self.preset_name())
                        }
                        Some(_) => Notice::MonitorUnavailable(self.preset_name()),
                    },
                    NoticeKind::ResizeRestart => Notice::ResizeRestart,
                };
                self.notify(n);
            }
        }
    }

    /// Closes the file, reporting the result; `saved` makes the notice of a
    /// successfully closed file.
    fn end_file(&mut self, saved: fn(PathBuf) -> Notice) {
        let nothing_written = self.file.is_active() && !self.file.is_open();
        match self.file.end() {
            Some(Ok(path)) => self.notify(saved(path)),
            Some(Err(e)) => self.notify(Notice::SaveFailed(e.to_string())),
            // Refused for lack of permission: say that, not "no frames",
            // also on later Start presses after the first permission notice.
            None if nothing_written && self.permission_denied_now => {
                if !self.permission_shown_now {
                    self.permission_shown_now = true;
                    self.notify(Notice::CapturePermissionNeeded);
                }
            }
            None if nothing_written => self.notify(Notice::NoFrames),
            None => {}
        }
    }

    fn start_pipeline(&mut self) {
        if self.pipeline.is_some() {
            return;
        }
        let Some(target) = self.target.as_ref() else {
            return;
        };
        self.generation += 1;
        let started = Pipeline::start(
            &self.deps.capture,
            target,
            &self.settings,
            &self.tx,
            self.generation,
        );
        match started {
            Ok(p) => {
                self.pipeline = Some(p);
                self.permission_notified = false;
            }
            Err(e) => {
                log::warn!("capture start failed: {e:#}");
                if e.chain().any(|c| c.is::<PermissionDenied>()) {
                    self.permission_denied_now = true;
                    if !self.permission_notified {
                        self.permission_notified = true;
                        self.permission_shown_now = true;
                        self.notify(Notice::CapturePermissionNeeded);
                    }
                }
                self.lose_target();
            }
        }
    }

    fn stop_pipeline(&mut self) {
        if let Some(p) = self.pipeline.take() {
            p.stop();
        }
    }

    /// Finds the capture target of the active preset, or the notice explaining why not.
    fn search(&self) -> Result<CaptureTarget, Notice> {
        let preset = self.settings.active().ok_or(Notice::NoPresets)?;
        let monitor = |device: &str, w: u32, h: u32| {
            self.deps
                .windows
                .monitors()
                .iter()
                .any(|m| m.device_name == device && m.width == w && m.height == h)
        };
        match &preset.target {
            PresetTarget::Window {
                exe_name,
                title_contains,
            } => {
                let windows = self.deps.windows.list_windows();
                match match_window(exe_name, title_contains, &windows) {
                    MatchResult::Unique(id) => Ok(CaptureTarget::Window(id)),
                    _ => Err(Notice::PresetNotFound(preset.name.clone())),
                }
            }
            PresetTarget::Monitor {
                device_name,
                width,
                height,
            } => {
                if monitor(device_name, *width, *height) {
                    Ok(CaptureTarget::Monitor {
                        device_name: device_name.clone(),
                    })
                } else {
                    Err(Notice::MonitorChanged(preset.name.clone()))
                }
            }
            PresetTarget::Region {
                device_name,
                monitor_width,
                monitor_height,
                rect,
            } => {
                if monitor(device_name, *monitor_width, *monitor_height) {
                    Ok(CaptureTarget::Region {
                        device_name: device_name.clone(),
                        rect: *rect,
                    })
                } else {
                    Err(Notice::MonitorChanged(preset.name.clone()))
                }
            }
        }
    }

    fn bind(&mut self, t: CaptureTarget) {
        self.target = Some(t);
        self.poll = WindowPoll::default();
        self.feed(Input::TargetFound);
    }

    /// Binds the active preset. A missing preset is silent here (reported on Start).
    fn activate(&mut self) {
        self.rebind(None);
    }

    /// Like [`activate`](Self::activate), but binding the same preset to the
    /// same target as `before` (preset id, target) does not notify PresetFound.
    fn rebind(&mut self, before: Option<(Option<PresetId>, Option<CaptureTarget>)>) {
        self.target = None;
        match self.search() {
            Ok(t) => {
                self.quiet_found = before == Some((self.settings.active_preset, Some(t.clone())));
                self.bind(t);
                self.quiet_found = false;
            }
            Err(Notice::NoPresets) => {}
            Err(n) => self.notify(n),
        }
    }

    fn retry_search(&mut self) {
        match self.search() {
            Ok(t) => {
                self.bind(t);
                self.feed(Input::StartPressed {
                    now: self.pts_now(),
                });
            }
            Err(n) => self.notify(n),
        }
    }

    fn windows_changed(&mut self) {
        let is_window = matches!(
            self.settings.active().map(|p| &p.target),
            Some(PresetTarget::Window { .. })
        );
        if self.state() == RecState::NoTarget && is_window {
            if let Ok(t) = self.search() {
                self.bind(t);
            }
        }
    }

    fn lose_target(&mut self) {
        self.target = None;
        self.feed(Input::TargetLost);
    }

    fn switch_preset(&mut self) {
        let Some(id) = self.settings.next_preset_id() else {
            return;
        };
        self.settings.active_preset = Some(id);
        (self.deps.on_settings)(&self.settings);
        self.notify(Notice::PresetSwitched(self.preset_name()));
        self.activate();
    }

    /// Only allowed outside recording (the UI blocks it); ignored otherwise.
    fn apply_settings(&mut self, s: Settings) {
        if matches!(self.state(), RecState::Recording | RecState::Tail { .. }) {
            log::warn!("settings change during recording ignored");
            return;
        }
        let before = (self.state() != RecState::NoTarget)
            .then(|| (self.settings.active_preset, self.target.clone()));
        self.stop_pipeline();
        self.file = FileSlot::Idle;
        self.recorder = recorder_for(&s);
        self.settings = s;
        self.report_state();
        self.rebind(before);
    }

    /// Ends a tail that receives no samples (encoder stalled, no frames ever)
    /// once engine time passes `Stop + M + TAIL_GRACE`.
    fn check_tail_deadline(&mut self) {
        let RecState::Tail { until } = self.state() else {
            self.tail_deadline = None;
            return;
        };
        if self.tail_deadline.is_none_or(|d| self.now < d) {
            return;
        }
        self.tail_deadline = None;
        if self.file.is_open() {
            self.feed(Input::SampleWritten { pts: until });
        } else {
            self.file_failed(Notice::NoFrames);
        }
    }

    fn on_frame(&mut self, f: BgraFrame) {
        let Some(p) = self.pipeline.as_mut() else {
            return; // stale frame from a stopped capture
        };
        match p.on_frame(f, self.now, &self.deps.encoder) {
            Ok(()) if p.has_stream() => self.encoder_warned = false,
            Ok(()) => {}
            Err(e) => self.encoder_unavailable(e),
        }
        self.check_resize();
    }

    fn check_resize(&mut self) {
        let now = self.now;
        if self
            .pipeline
            .as_mut()
            .is_some_and(|p| p.resize_settled(now))
        {
            self.feed(Input::ResizeSettled);
        }
    }

    fn on_sample(&mut self, s: EncodedSample) {
        let Some(p) = self.pipeline.as_ref() else {
            return;
        };
        if self.file.is_active() {
            let dir = &self.settings.output_dir;
            if let Err(e) = self.file.write(&s, p, self.deps.files.as_ref(), dir) {
                self.file_failed(Notice::SaveFailed(e.to_string()));
            }
        }
        if let Some(p) = self.pipeline.as_mut() {
            p.ring.push(s.clone());
        }
        self.feed(Input::SampleWritten { pts: s.pts });
    }

    fn file_failed(&mut self, n: Notice) {
        self.file = FileSlot::Idle;
        self.notify(n);
        self.feed(Input::FileFailed);
    }

    /// No encoder could be created (the pipeline retries later): a recording
    /// waiting for its first sample fails, otherwise the user is told once
    /// per outage that nothing is being buffered.
    fn encoder_unavailable(&mut self, e: anyhow::Error) {
        log::warn!("encoder unavailable: {e:#}");
        let warned = std::mem::replace(&mut self.encoder_warned, true);
        if self.file.is_active() {
            self.file_failed(Notice::EncoderFailed);
        } else if !warned {
            self.notify(Notice::EncoderUnavailable);
        }
    }

    /// Encoding failed: start a fresh stream with the next frame; a recording
    /// in progress is reported as failed.
    fn encoder_failed(&mut self, e: anyhow::Error) {
        log::warn!("encoder failed: {e:#}");
        if let Some(p) = self.pipeline.as_mut() {
            p.reset_stream();
        }
        if self.file.is_open() {
            // What was written is valid: finish it, then back to Ready.
            self.end_file(Notice::RecordingInterrupted);
            self.feed(Input::FileFailed);
        } else if self.file.is_active() {
            self.file_failed(Notice::EncoderFailed);
        }
    }

    /// Liveness and minimized checks for window targets, every [`POLL_INTERVAL`].
    fn poll_window(&mut self) {
        let Some(CaptureTarget::Window(id)) = self.target else {
            return;
        };
        if self
            .poll
            .last
            .is_some_and(|last| self.now.saturating_sub(last) < POLL_INTERVAL)
        {
            return;
        }
        self.poll.last = Some(self.now);
        if !self.deps.windows.is_alive(id) {
            self.lose_target();
            return;
        }
        let minimized = self.deps.windows.is_minimized(id);
        let became_minimized = minimized && !self.poll.minimized;
        self.poll.minimized = minimized;
        if became_minimized {
            self.feed(Input::Minimized(true));
        }
    }

    /// Saves a file in progress and stops capturing.
    fn shutdown(&mut self) {
        if self.file.is_active() {
            self.apply(Output::EndFile);
        }
        self.stop_pipeline();
    }
}

/// Runs the engine on its own thread: `recv_timeout(until the next frame is due)` → `handle`, then
/// `tick` with an `Instant`-based clock. Stops after `Command::Shutdown`.
pub fn spawn_engine(deps: EngineDeps, settings: Settings) -> (Sender<Command>, JoinHandle<()>) {
    let (tx, rx) = channel();
    let engine_tx = tx.clone();
    let handle = std::thread::Builder::new()
        .name("sr-engine".into())
        .spawn(move || {
            let origin = Instant::now();
            let mut engine = Engine::new(deps, settings, engine_tx);
            loop {
                match rx.recv_timeout(engine.wait_time(origin.elapsed())) {
                    Ok(Command::Shutdown) => {
                        engine.handle(Command::Shutdown, origin.elapsed());
                        break;
                    }
                    Ok(c) => engine.handle(c, origin.elapsed()),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                engine.tick(origin.elapsed());
            }
        })
        .expect("spawn engine thread");
    (tx, handle)
}
