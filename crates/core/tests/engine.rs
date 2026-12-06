//! Engine scenario tests with fakes (fps 10; time moves via `tick`).
use sr_core::fakes::{
    FakeCapture, FakeCaptureState, FakeEncoder, FakeEncoderLog, FakeWindows, MemFiles,
    RecordingNotifier,
};
use sr_core::{
    summarize, BgraFrame, CaptureEvent, CaptureTarget, Command, Engine, EngineDeps, Fmp4Summary,
    MonitorInfo, Notice, Preset, PresetTarget, RecState, Rect, Settings, WindowId, WindowInfo,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const STEP: Duration = Duration::from_millis(100);

fn win(id: isize, exe: &str, title: &str) -> WindowInfo {
    WindowInfo {
        id: WindowId(id),
        exe_name: exe.into(),
        title: title.into(),
    }
}

fn window_preset(name: &str) -> Preset {
    Preset {
        id: uuid::Uuid::new_v4(),
        name: name.into(),
        target: PresetTarget::Window {
            exe_name: "game.exe".into(),
            title_contains: "Game".into(),
        },
    }
}

fn settings(pre: u32, post: u32, presets: Vec<Preset>) -> Settings {
    Settings {
        pre_roll_secs: pre,
        post_roll_secs: post,
        fps: 10,
        output_dir: PathBuf::from("Z:/sr-engine-test-does-not-exist"),
        active_preset: presets.first().map(|p| p.id),
        presets,
        ..Settings::default()
    }
}

struct H {
    eng: Engine,
    win: Arc<FakeWindows>,
    cap: Arc<Mutex<FakeCaptureState>>,
    enc: Arc<Mutex<FakeEncoderLog>>,
    notes: Arc<RecordingNotifier>,
    files: MemFiles,
    states: Arc<Mutex<Vec<RecState>>>,
    saved: Arc<Mutex<Vec<Settings>>>,
    now: Duration,
    /// Size of the frame sent before every tick; `None` sends nothing.
    frame: Option<(u32, u32)>,
    rx: Receiver<Command>,
}

impl H {
    fn new(s: Settings, windows: Vec<WindowInfo>) -> H {
        Self::with_monitors(s, windows, vec![])
    }

    fn with_monitors(s: Settings, windows: Vec<WindowInfo>, monitors: Vec<MonitorInfo>) -> H {
        let win = Arc::new(FakeWindows::new());
        win.set_windows(windows);
        win.set_monitors(monitors);
        let cap = Arc::new(Mutex::new(FakeCaptureState::default()));
        let enc = Arc::new(Mutex::new(FakeEncoderLog::default()));
        let notes = Arc::new(RecordingNotifier::new());
        let files = MemFiles::new();
        let states = Arc::new(Mutex::new(Vec::new()));
        let saved = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(AtomicI64::new(0));
        let deps = EngineDeps {
            capture: {
                let cap = cap.clone();
                Box::new(move || Box::new(FakeCapture::new(cap.clone())))
            },
            encoder: {
                let enc = enc.clone();
                Box::new(move |p| FakeEncoder::create(p, enc.clone()))
            },
            windows: win.clone(),
            notifier: notes.clone(),
            files: Box::new(files.clone()),
            now_local: Box::new(move || {
                let n = clock.fetch_add(1, Ordering::SeqCst);
                chrono::NaiveDate::from_ymd_opt(2026, 12, 6)
                    .unwrap()
                    .and_hms_opt(12, 0, 0)
                    .unwrap()
                    + chrono::Duration::seconds(n)
            }),
            on_state: {
                let states = states.clone();
                Box::new(move |st| states.lock().unwrap().push(st))
            },
            on_settings: {
                let saved = saved.clone();
                Box::new(move |s| saved.lock().unwrap().push(s.clone()))
            },
        };
        let (tx, rx) = channel();
        let eng = Engine::new(deps, s, tx);
        H {
            eng,
            win,
            cap,
            enc,
            notes,
            files,
            states,
            saved,
            now: Duration::ZERO,
            frame: Some((320, 240)),
            rx,
        }
    }

    fn cmd(&mut self, c: Command) {
        self.eng.handle(c, self.now);
    }

    /// Emits `ev` through the running capture's sink and returns the command it produced.
    fn capture_cmd(&mut self, ev: CaptureEvent) -> Command {
        let mut st = self.cap.lock().unwrap();
        let sink = st.sink.as_mut().expect("capture running");
        sink(ev);
        drop(st);
        self.rx.try_recv().expect("sink sends a command")
    }

    /// Emits `ev` through the capture sink and lets the engine handle it.
    fn capture(&mut self, ev: CaptureEvent) {
        let c = self.capture_cmd(ev);
        self.cmd(c);
    }

    fn send_frame(&mut self, sz: (u32, u32)) {
        self.capture(CaptureEvent::Frame(frame(sz)));
    }

    /// Advances time in 100 ms steps, sending a frame (if set) before every tick.
    fn run(&mut self, secs: f64) {
        self.run_steps(secs, STEP);
    }

    /// Like [`run`](Self::run) with a custom tick step.
    fn run_steps(&mut self, secs: f64, step: Duration) {
        let steps = (secs / step.as_secs_f64()).round() as u32;
        for _ in 0..steps {
            self.now += step;
            if let Some(sz) = self.frame {
                if self.capturing() {
                    self.send_frame(sz);
                }
            }
            self.eng.tick(self.now);
        }
    }

    fn capturing(&self) -> bool {
        self.cap.lock().unwrap().running
    }

    fn state(&self) -> RecState {
        self.eng.state()
    }

    fn summaries(&self) -> Vec<Fmp4Summary> {
        self.files
            .paths()
            .iter()
            .map(|p| summarize(&self.files.bytes(p).unwrap()).expect("valid fmp4"))
            .collect()
    }

    fn saved_count(&self) -> usize {
        self.notes
            .all()
            .iter()
            .filter(|n| matches!(n, Notice::Saved(_)))
            .count()
    }
}

fn frame((w, h): (u32, u32)) -> BgraFrame {
    BgraFrame {
        width: w,
        height: h,
        data: vec![90; (w * h * 4) as usize],
    }
}

fn game_window() -> WindowInfo {
    win(1, "C:\\Games\\game.exe", "My Game")
}

#[test]
fn preroll_included() {
    let mut h = H::new(
        settings(5, 2, vec![window_preset("Game")]),
        vec![game_window()],
    );
    assert_eq!(h.state(), RecState::Ready);
    h.run(20.0);
    h.cmd(Command::Start);
    assert_eq!(h.state(), RecState::Recording);
    h.run(3.0);
    h.cmd(Command::Stop);
    h.run(3.0);
    assert_eq!(h.state(), RecState::Ready);
    let paths = h.files.paths();
    assert_eq!(paths.len(), 1);
    assert!(paths[0]
        .to_string_lossy()
        .contains("Game_2026-12-06_12-00-"));
    let s = &h.summaries()[0];
    let total = s.total_duration.as_secs_f64();
    assert!((10.0..=11.2).contains(&total), "duration {total}");
    assert_eq!((s.width, s.height), (320, 240));
    assert!(h.notes.all().contains(&Notice::Saved(paths[0].clone())));
    assert!(h.capturing(), "buffer keeps running with N > 0");
    let st = h.states.lock().unwrap().clone();
    assert!(st.contains(&RecState::Recording));
    assert_eq!(st.last(), Some(&RecState::Ready));
}

#[test]
fn tail_continues_after_stop() {
    let mut h = H::new(
        settings(5, 2, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.run(2.0);
    h.cmd(Command::Start);
    h.run(1.0);
    h.cmd(Command::Stop);
    h.run(1.5);
    assert!(matches!(h.state(), RecState::Tail { .. }));
    assert_eq!(
        h.saved_count(),
        0,
        "file must not be closed before M elapses"
    );
    h.run(1.0);
    assert_eq!(h.state(), RecState::Ready);
    assert_eq!(h.saved_count(), 1);
}

#[test]
fn zero_preroll_no_capture_until_start() {
    let mut h = H::new(
        settings(0, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.run(2.0);
    assert_eq!(h.state(), RecState::Ready);
    assert!(!h.capturing());
    assert_eq!(h.cap.lock().unwrap().starts, 0);
    h.cmd(Command::Start);
    assert!(h.capturing());
    h.run(2.0);
    h.cmd(Command::Stop);
    h.run(2.0);
    assert_eq!(h.state(), RecState::Ready);
    assert!(!h.capturing());
    assert_eq!(h.saved_count(), 1);
    let s = &h.summaries()[0];
    let total = s.total_duration.as_secs_f64();
    assert!((2.5..=3.2).contains(&total), "duration {total}");
}

#[test]
fn zero_preroll_each_file_starts_fresh_stream() {
    let mut h = H::new(
        settings(0, 0, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.cmd(Command::Start);
    h.run(1.5);
    h.cmd(Command::Stop);
    h.run(0.5);
    h.cmd(Command::Start);
    h.run(0.5);
    h.cmd(Command::Stop);
    assert_eq!(h.saved_count(), 2);
    let s = h.summaries();
    assert_eq!(s.len(), 2);
    assert!(s.iter().all(|s| s.sample_count > 0));
    assert_eq!(
        h.enc.lock().unwrap().params.len(),
        2,
        "new encoder per file"
    );
}

#[test]
fn ambiguous_window_not_bound() {
    let mut h = H::new(
        settings(5, 2, vec![window_preset("Game")]),
        vec![game_window(), win(2, "game.exe", "Game launcher")],
    );
    assert_eq!(h.notes.take(), vec![Notice::PresetNotFound("Game".into())]);
    assert_eq!(h.state(), RecState::NoTarget);
    assert!(!h.capturing());
    h.cmd(Command::Start);
    assert_eq!(h.notes.take(), vec![Notice::PresetNotFound("Game".into())]);
    h.run(2.0);
    assert_eq!(h.state(), RecState::NoTarget);
    assert!(h.files.paths().is_empty());
}

#[test]
fn start_retry_binds_when_window_appeared() {
    let mut h = H::new(settings(5, 1, vec![window_preset("Game")]), vec![]);
    h.notes.take();
    h.win.set_windows(vec![game_window()]);
    h.cmd(Command::Start);
    assert_eq!(h.state(), RecState::Recording);
    assert_eq!(h.notes.take(), vec![Notice::PresetFound("Game".into())]);
    h.run(1.0);
    h.cmd(Command::Stop);
    h.run(1.5);
    assert_eq!(h.saved_count(), 1);
}

#[test]
fn late_window_binds_via_windows_changed() {
    let mut h = H::new(settings(5, 1, vec![window_preset("Game")]), vec![]);
    assert_eq!(h.notes.take(), vec![Notice::PresetNotFound("Game".into())]);
    h.cmd(Command::WindowsChanged);
    assert!(h.notes.take().is_empty(), "repeat search is silent");
    h.win.add_window(game_window());
    h.cmd(Command::WindowsChanged);
    assert_eq!(h.notes.take(), vec![Notice::PresetFound("Game".into())]);
    assert_eq!(h.state(), RecState::Ready);
    assert!(h.capturing());
    assert_eq!(
        h.cap.lock().unwrap().target,
        Some(CaptureTarget::Window(WindowId(1)))
    );
    h.run(4.0);
    h.cmd(Command::Start);
    h.cmd(Command::Stop);
    h.run(1.5);
    let total = h.summaries()[0].total_duration.as_secs_f64();
    assert!(total >= 4.0, "buffer was filling: {total}");
}

#[test]
fn title_change_after_bind_ignored() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(1.0);
    h.win.set_title(WindowId(1), "Something else");
    h.cmd(Command::WindowsChanged);
    h.run(1.0);
    assert!(h.notes.take().is_empty());
    assert_eq!(h.state(), RecState::Ready);
    h.cmd(Command::Start);
    h.run(1.0);
    h.cmd(Command::Stop);
    h.run(1.5);
    assert_eq!(h.saved_count(), 1);
}

#[test]
fn window_closed_during_recording_saves() {
    let mut h = H::new(
        settings(5, 2, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(2.0);
    h.cmd(Command::Start);
    h.run(1.0);
    h.capture(CaptureEvent::Closed);
    let notes = h.notes.take();
    let path = h.files.paths()[0].clone();
    assert!(notes.contains(&Notice::Saved(path)), "{notes:?}");
    assert!(
        notes.contains(&Notice::WindowClosed("Game".into())),
        "{notes:?}"
    );
    assert_eq!(h.state(), RecState::NoTarget);
    assert!(!h.capturing());
    assert!(h.summaries()[0].sample_count > 0);
}

#[test]
fn dead_window_detected_by_polling() {
    let mut h = H::new(
        settings(5, 2, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(1.0);
    h.win.set_alive(WindowId(1), false);
    h.run(0.5);
    assert_eq!(h.notes.take(), vec![Notice::WindowClosed("Game".into())]);
    assert_eq!(h.state(), RecState::NoTarget);
}

#[test]
fn minimized_notified_once_per_transition() {
    let mut h = H::new(
        settings(5, 2, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(1.0);
    h.win.set_minimized(WindowId(1), true);
    h.run(2.0);
    assert_eq!(h.notes.take(), vec![Notice::Minimized]);
    h.win.set_minimized(WindowId(1), false);
    h.run(1.0);
    h.win.set_minimized(WindowId(1), true);
    h.run(1.0);
    assert_eq!(h.notes.take(), vec![Notice::Minimized]);
}

#[test]
fn next_preset_blocked_while_recording() {
    let a = window_preset("A");
    let mut b = window_preset("B");
    b.target = PresetTarget::Window {
        exe_name: "other.exe".into(),
        title_contains: String::new(),
    };
    let s = settings(5, 1, vec![a.clone(), b.clone()]);
    let mut h = H::new(s, vec![game_window(), win(7, "other.exe", "Other")]);
    h.notes.take();
    h.run(1.0);
    h.cmd(Command::Start);
    h.cmd(Command::NextPreset);
    assert_eq!(h.notes.take(), vec![Notice::SwitchBlocked]);
    assert_eq!(h.state(), RecState::Recording);
    assert!(h.saved.lock().unwrap().is_empty());
    h.cmd(Command::Stop);
    h.run(1.5);
    h.notes.take();
    h.cmd(Command::NextPreset);
    assert_eq!(
        h.notes.take(),
        vec![
            Notice::PresetSwitched("B".into()),
            Notice::PresetFound("B".into())
        ]
    );
    assert_eq!(h.state(), RecState::Ready);
    let saved = h.saved.lock().unwrap().clone();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].active_preset, Some(b.id));
    assert_eq!(
        h.cap.lock().unwrap().target,
        Some(CaptureTarget::Window(WindowId(7)))
    );
}

#[test]
fn no_presets_on_start() {
    let mut h = H::new(settings(5, 1, vec![]), vec![game_window()]);
    assert!(h.notes.take().is_empty());
    h.cmd(Command::Start);
    assert_eq!(h.notes.take(), vec![Notice::NoPresets]);
    assert_eq!(h.state(), RecState::NoTarget);
}

#[test]
fn resize_restarts_buffer_when_ready() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(3.0);
    h.frame = Some((400, 300));
    h.run(1.5);
    assert!(h.notes.all().is_empty(), "size not settled yet");
    h.run(1.0);
    assert_eq!(h.notes.take(), vec![Notice::ResizeRestart]);
    h.run(3.0);
    assert!(h.notes.take().is_empty(), "once per change");
    h.cmd(Command::Start);
    h.cmd(Command::Stop);
    h.run(1.5);
    let s = &h.summaries()[0];
    assert_eq!((s.width, s.height), (400, 300));
    assert!(
        s.total_duration.as_secs_f64() <= 4.5,
        "old pre-roll dropped"
    );
}

#[test]
fn resize_during_recording_deferred() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(1.0);
    h.cmd(Command::Start);
    h.frame = Some((400, 300));
    h.run(3.0);
    assert!(h.notes.all().is_empty());
    h.cmd(Command::Stop);
    h.run(1.5);
    let notes = h.notes.take();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(matches!(notes[0], Notice::Saved(_)));
    assert_eq!(notes[1], Notice::ResizeRestart);
    let s = &h.summaries()[0];
    assert_eq!(
        (s.width, s.height),
        (320, 240),
        "size fixed during recording"
    );
}

#[test]
fn save_failure_reported() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(2.0);
    h.files.set_fail(true);
    h.cmd(Command::Start);
    h.run(1.0);
    let notes = h.notes.take();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(matches!(notes[0], Notice::SaveFailed(_)));
    assert_eq!(h.state(), RecState::Ready);
    assert!(h.capturing(), "buffer keeps running");
    h.files.set_fail(false);
    h.cmd(Command::Start);
    h.run(1.0);
    h.cmd(Command::Stop);
    h.run(1.5);
    assert_eq!(h.saved_count(), 1);
    assert_eq!(h.state(), RecState::Ready);
    assert!(h.summaries()[0].total_duration.as_secs_f64() >= 3.0);
}

#[test]
fn odd_window_size_cropped_not_scaled() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.frame = Some((321, 241));
    h.run(1.0);
    let log = h.enc.lock().unwrap();
    assert_eq!(log.params[0].width, 320);
    assert_eq!(log.params[0].height, 240);
    assert!(log.frames.iter().all(|&f| f == (320, 240)));
}

fn monitor() -> MonitorInfo {
    MonitorInfo {
        device_name: "\\\\.\\DISPLAY1".into(),
        width: 1280,
        height: 720,
        x: 0,
        y: 0,
    }
}

#[test]
fn region_crops() {
    let rect = Rect {
        x: 100,
        y: 50,
        w: 200,
        h: 120,
    };
    let p = Preset {
        id: uuid::Uuid::new_v4(),
        name: "Region".into(),
        target: PresetTarget::Region {
            device_name: "\\\\.\\DISPLAY1".into(),
            monitor_width: 1280,
            monitor_height: 720,
            rect,
        },
    };
    let mut h = H::with_monitors(settings(5, 1, vec![p]), vec![], vec![monitor()]);
    assert_eq!(h.notes.take(), vec![Notice::PresetFound("Region".into())]);
    assert_eq!(
        h.cap.lock().unwrap().target,
        Some(CaptureTarget::Region {
            device_name: "\\\\.\\DISPLAY1".into(),
            rect
        })
    );
    h.frame = Some((1280, 720));
    h.run(1.0);
    let log = h.enc.lock().unwrap();
    assert!(!log.frames.is_empty());
    assert!(
        log.frames.iter().all(|&f| f == (200, 120)),
        "{:?}",
        log.frames
    );
}

#[test]
fn monitor_changed_not_bound() {
    let p = Preset {
        id: uuid::Uuid::new_v4(),
        name: "Screen".into(),
        target: PresetTarget::Monitor {
            device_name: "\\\\.\\DISPLAY1".into(),
            width: 1920,
            height: 1080,
        },
    };
    let mut h = H::with_monitors(settings(5, 1, vec![p]), vec![], vec![monitor()]);
    assert_eq!(
        h.notes.take(),
        vec![Notice::MonitorChanged("Screen".into())]
    );
    h.cmd(Command::Start);
    assert_eq!(
        h.notes.take(),
        vec![Notice::MonitorChanged("Screen".into())]
    );
    assert_eq!(h.state(), RecState::NoTarget);
}

#[test]
fn settings_changed_rebuilds_pipeline() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.run(1.0);
    let mut s = settings(0, 1, vec![window_preset("New")]);
    s.fps = 10;
    h.notes.take();
    h.cmd(Command::SettingsChanged(s));
    assert_eq!(h.state(), RecState::Ready);
    assert!(!h.capturing(), "N=0 now: no capture until Start");
    assert_eq!(h.notes.take(), vec![Notice::PresetFound("New".into())]);
}

#[test]
fn stale_frame_after_restart_dropped() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(1.0);
    assert_eq!(h.cap.lock().unwrap().starts, 1);
    h.frame = Some((400, 300));
    let mut steps = 0;
    while !h.notes.all().contains(&Notice::ResizeRestart) {
        h.run(0.1);
        steps += 1;
        assert!(steps < 50, "resize never settled");
    }
    assert_eq!(h.cap.lock().unwrap().starts, 2, "capture restarted");
    h.notes.take();
    // Events of the first capture (generation 1) handled only after the restart.
    h.cmd(Command::FrameReady { generation: 1 });
    h.cmd(Command::Capture {
        generation: 1,
        event: CaptureEvent::Frame(frame((320, 240))),
    });
    h.run(3.0);
    assert!(h.notes.take().is_empty(), "no second ResizeRestart");
    h.cmd(Command::Start);
    h.cmd(Command::Stop);
    h.run(1.5);
    let s = &h.summaries()[0];
    assert_eq!((s.width, s.height), (400, 300));
    let log = h.enc.lock().unwrap();
    assert_eq!(log.params.len(), 2);
    assert_eq!((log.params[1].width, log.params[1].height), (400, 300));
}

#[test]
fn stop_without_any_frames_ends_tail() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.frame = None;
    h.notes.take();
    h.cmd(Command::Start);
    h.run(1.0);
    h.cmd(Command::Stop);
    h.run(2.5);
    assert!(
        matches!(h.state(), RecState::Tail { .. }),
        "deadline is M + 2 s"
    );
    h.run(1.0);
    assert_eq!(h.state(), RecState::Ready);
    assert_eq!(h.notes.take(), vec![Notice::NoFrames]);
    assert!(h.files.paths().is_empty());
}

#[test]
fn stop_without_any_frames_zero_post_roll() {
    let mut h = H::new(
        settings(5, 0, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.frame = None;
    h.notes.take();
    h.cmd(Command::Start);
    h.run(1.0);
    h.cmd(Command::Stop);
    assert_eq!(h.state(), RecState::Ready);
    assert_eq!(h.notes.take(), vec![Notice::NoFrames]);
}

#[test]
fn tail_ends_by_deadline_when_samples_stop() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(2.0);
    h.cmd(Command::Start);
    h.run(1.0);
    h.cmd(Command::Stop);
    h.enc.lock().unwrap().stalled = true;
    h.run(2.5);
    assert!(matches!(h.state(), RecState::Tail { .. }));
    assert_eq!(h.saved_count(), 0);
    h.run(1.0);
    assert_eq!(h.state(), RecState::Ready);
    assert_eq!(h.saved_count(), 1);
    assert!(h.summaries()[0].sample_count > 0);
}

#[test]
fn unchanged_settings_do_not_renotify() {
    let s = settings(5, 1, vec![window_preset("Game")]);
    let mut h = H::new(s.clone(), vec![game_window()]);
    h.notes.take();
    h.run(1.0);
    h.cmd(Command::SettingsChanged(s.clone()));
    assert!(h.notes.take().is_empty());
    assert_eq!(h.state(), RecState::Ready);
    assert!(h.capturing());
    // A different window for the same preset is announced.
    h.win.set_windows(vec![win(5, "game.exe", "Game 2")]);
    h.cmd(Command::SettingsChanged(s));
    assert_eq!(h.notes.take(), vec![Notice::PresetFound("Game".into())]);
}

#[test]
fn slow_ticks_keep_real_time_pts() {
    let mut h = H::new(
        settings(0, 0, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.cmd(Command::Start);
    h.run_steps(10.01, Duration::from_millis(130));
    h.cmd(Command::Stop);
    let total = h.summaries()[0].total_duration.as_secs_f64();
    assert!((9.7..=10.3).contains(&total), "duration {total}");
}

#[test]
fn encoder_failure_in_ready_recreates_stream() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(1.0);
    h.enc.lock().unwrap().fail = true;
    h.run(0.1);
    h.enc.lock().unwrap().fail = false;
    h.run(3.0);
    assert!(h.notes.take().is_empty());
    assert_eq!(h.state(), RecState::Ready);
    assert!(
        h.enc.lock().unwrap().params.len() >= 2,
        "new encoder created"
    );
    h.cmd(Command::Start);
    h.cmd(Command::Stop);
    h.run(1.5);
    assert_eq!(h.saved_count(), 1);
    let total = h.summaries()[0].total_duration.as_secs_f64();
    assert!(
        (3.5..=4.5).contains(&total),
        "buffer restarted after failure: {total}"
    );
}

#[test]
fn encoder_failure_while_recording_reports_interrupted_file() {
    let mut h = H::new(
        settings(5, 2, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.run(2.0);
    h.cmd(Command::Start);
    h.run(1.05);
    h.enc.lock().unwrap().fail = true;
    h.run(0.1);
    let notes = h.notes.take();
    let path = h.files.paths()[0].clone();
    assert_eq!(notes, vec![Notice::RecordingInterrupted(path)]);
    assert_eq!(h.saved_count(), 0, "not reported as a normal save");
    assert_eq!(h.state(), RecState::Ready);
    let s = &h.summaries()[0];
    assert_eq!(s.sample_count, 31, "pending GOP was written by finish()");
    h.enc.lock().unwrap().fail = false;
    h.run(1.0);
    assert_eq!(h.state(), RecState::Ready);
}

#[test]
fn frame_flood_keeps_only_latest() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    // The capture delivers a burst of frames before the engine gets to run.
    {
        let mut st = h.cap.lock().unwrap();
        let sink = st.sink.as_mut().expect("capture running");
        for _ in 0..50 {
            sink(CaptureEvent::Frame(frame((128, 128))));
        }
        sink(CaptureEvent::Frame(frame((320, 240))));
    }
    let cmds: Vec<Command> = h.rx.try_iter().collect();
    assert_eq!(cmds.len(), 1, "one wakeup for a burst of frames");
    for c in cmds {
        h.cmd(c);
    }
    let log = h.enc.lock().unwrap();
    assert_eq!(log.params.len(), 1);
    assert_eq!(
        (log.params[0].width, log.params[0].height),
        (320, 240),
        "only the newest frame is processed"
    );
}

#[test]
fn encoder_create_failure_backs_off_and_notifies_once() {
    let mut h = H::new(
        settings(5, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.enc.lock().unwrap().fail_create = true;
    let attempts = |h: &H| h.enc.lock().unwrap().create_attempts;
    h.run(2.0);
    assert_eq!(attempts(&h), 1, "no retry per frame");
    assert_eq!(h.notes.take(), vec![Notice::EncoderUnavailable]);
    h.run(1.5);
    assert_eq!(attempts(&h), 2, "retried after the back-off");
    assert!(h.notes.take().is_empty(), "notified once");
    h.frame = Some((400, 300));
    h.run(0.1);
    assert_eq!(attempts(&h), 3, "a new output size is tried at once");
    h.enc.lock().unwrap().fail_create = false;
    h.run(3.1);
    assert_eq!(h.enc.lock().unwrap().params.len(), 1, "recovered");
    h.cmd(Command::Start);
    h.cmd(Command::Stop);
    h.run(1.5);
    assert_eq!(h.saved_count(), 1);
    assert_eq!(h.notes.take().len(), 1, "only Saved");
    // A later outage is reported again.
    h.enc.lock().unwrap().fail_create = true;
    h.enc.lock().unwrap().fail = true;
    h.run(0.2);
    assert_eq!(h.notes.take(), vec![Notice::EncoderUnavailable]);
}

#[test]
fn encoder_create_failure_fails_waiting_recording() {
    let mut h = H::new(
        settings(0, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.notes.take();
    h.enc.lock().unwrap().fail_create = true;
    h.cmd(Command::Start);
    h.run(0.1);
    assert_eq!(h.notes.take(), vec![Notice::EncoderFailed]);
    assert_eq!(h.state(), RecState::Ready);
    assert!(h.files.paths().is_empty());
}

#[test]
fn idle_without_pipeline_waits_poll_interval() {
    let mut h = H::new(
        settings(0, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    assert!(!h.capturing());
    assert_eq!(h.eng.wait_time(h.now), Duration::from_millis(250));
    h.cmd(Command::Start);
    h.run(0.5);
    assert!(
        h.eng.wait_time(h.now) <= Duration::from_millis(100),
        "fps 10 while capturing"
    );
}

#[test]
fn file_synced_per_fragment() {
    let mut h = H::new(
        settings(2, 1, vec![window_preset("Game")]),
        vec![game_window()],
    );
    h.run(2.0);
    h.cmd(Command::Start);
    h.run(0.15);
    let opened = h.files.syncs();
    assert!(opened >= 1, "init segment and pre-roll synced: {opened}");
    h.run(2.0);
    let during = h.files.syncs();
    assert!(during >= opened + 2, "one sync per GOP fragment: {during}");
    h.cmd(Command::Stop);
    h.run(1.5);
    assert_eq!(h.saved_count(), 1);
    assert!(h.files.syncs() > during, "finish synced");
}

#[test]
fn lost_monitor_target_not_called_window() {
    let p = Preset {
        id: uuid::Uuid::new_v4(),
        name: "Screen".into(),
        target: PresetTarget::Monitor {
            device_name: "\\\\.\\DISPLAY1".into(),
            width: 1280,
            height: 720,
        },
    };
    let mut h = H::with_monitors(settings(5, 1, vec![p]), vec![], vec![monitor()]);
    assert_eq!(h.notes.take(), vec![Notice::PresetFound("Screen".into())]);
    h.frame = Some((1280, 720));
    h.run(0.5);
    h.capture(CaptureEvent::Closed);
    assert_eq!(
        h.notes.take(),
        vec![Notice::MonitorUnavailable("Screen".into())]
    );
    assert_eq!(h.state(), RecState::NoTarget);
}

fn screen_preset() -> Preset {
    Preset {
        id: uuid::Uuid::new_v4(),
        name: "Screen".into(),
        target: PresetTarget::Monitor {
            device_name: "\\\\.\\DISPLAY1".into(),
            width: 1280,
            height: 720,
        },
    }
}

fn denied_count(h: &H) -> usize {
    h.notes
        .all()
        .iter()
        .filter(|n| **n == Notice::CapturePermissionNeeded)
        .count()
}

#[test]
fn permission_denied_notifies_once() {
    let s = settings(5, 1, vec![screen_preset()]);
    let mut h = H::with_monitors(s.clone(), vec![], vec![monitor()]);
    h.cap.lock().unwrap().deny_permission = true;
    h.cmd(Command::SettingsChanged(s.clone()));
    h.cmd(Command::WindowsChanged);
    h.cmd(Command::SettingsChanged(s));
    h.cmd(Command::WindowsChanged);
    assert_eq!(denied_count(&h), 1);
    assert!(!h.cap.lock().unwrap().running);
}

#[test]
fn permission_notice_again_after_success() {
    let s = settings(5, 1, vec![screen_preset()]);
    let mut h = H::with_monitors(s.clone(), vec![], vec![monitor()]);
    h.cap.lock().unwrap().deny_permission = true;
    h.cmd(Command::SettingsChanged(s.clone()));
    assert_eq!(denied_count(&h), 1);
    h.cap.lock().unwrap().deny_permission = false;
    h.cmd(Command::SettingsChanged(s.clone()));
    assert!(h.cap.lock().unwrap().running);
    h.cap.lock().unwrap().deny_permission = true;
    h.cmd(Command::SettingsChanged(s));
    assert_eq!(denied_count(&h), 2);
}

#[test]
fn permission_denied_skips_found_and_lost_notices() {
    let s = settings(5, 1, vec![screen_preset()]);
    let mut h = H::with_monitors(s.clone(), vec![], vec![monitor()]);
    let start = h.notes.all().len();
    h.cap.lock().unwrap().deny_permission = true;
    h.cmd(Command::SettingsChanged(s.clone()));
    h.cmd(Command::SettingsChanged(s));
    let notes = h.notes.all();
    assert_eq!(notes[start..], [Notice::CapturePermissionNeeded]);
    assert_eq!(h.state(), RecState::NoTarget);
}

#[test]
fn start_without_permission_says_permission_not_no_frames() {
    let s = settings(0, 1, vec![screen_preset()]);
    let mut h = H::with_monitors(s.clone(), vec![], vec![monitor()]);
    h.cap.lock().unwrap().deny_permission = true;
    let start = h.notes.all().len();
    h.cmd(Command::Start);
    h.cmd(Command::Start);
    let notes = h.notes.all();
    assert!(!notes[start..].contains(&Notice::NoFrames), "{notes:?}");
    assert_eq!(denied_count(&h), 2, "{notes:?}");
    assert!(!h.cap.lock().unwrap().running);
}
