//! End-to-end smoke run of the real pipeline: WGC capture → engine → Media
//! Foundation H.264 → fragmented MP4, then checks the file with sr-core's
//! fMP4 summary and Media Foundation's own parser and decoder.
//!
//! ```text
//! cargo run -p sr-win --example smoke -- --exe notepad.exe --title "" \
//!     --pre 5 --post 3 --record 4 --out %TEMP%\sr [--fps 30] [--minimize-after 2]
//! ```
//! `smoke --verify <file>` only runs the Media Foundation check on a file.
//! `--minimize-after <secs>` minimizes the recorded window that many seconds
//! after Start (and restores it at the end).
//! Exits non-zero when the window is not found, saving fails or times out, or
//! the file does not check out.
#[cfg(windows)]
use anyhow::{anyhow, bail, Context, Result};
#[cfg(windows)]
use sr_core::{
    match_window, spawn_engine, Command, EngineDeps, MatchResult, Notice, Notifier, Preset,
    PresetTarget, RecState, Settings, StdFiles, WindowId, WindowSystem,
};
#[cfg(windows)]
use sr_win::{create_encoder, ToastNotifier, WgcCapture, WinWindowSystem, POWERSHELL_APP_ID};
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
#[cfg(windows)]
use std::sync::Arc;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
struct Args {
    exe: String,
    title: String,
    pre: u32,
    post: u32,
    record: u64,
    out: PathBuf,
    fps: u32,
    minimize_after: Option<u64>,
}

#[cfg(windows)]
fn parse_args() -> Result<Args> {
    let mut it = std::env::args().skip(1);
    let (mut exe, mut title, mut pre, mut post, mut record, mut out) =
        (None, None, None, None, None, None);
    let (mut fps, mut minimize_after) = (30, None);
    while let Some(flag) = it.next() {
        let mut value = || it.next().ok_or_else(|| anyhow!("{flag} needs a value"));
        match flag.as_str() {
            "--exe" => exe = Some(value()?),
            "--title" => title = Some(value()?),
            "--pre" => pre = Some(value()?.parse()?),
            "--post" => post = Some(value()?.parse()?),
            "--record" => record = Some(value()?.parse()?),
            "--out" => out = Some(PathBuf::from(value()?)),
            "--fps" => fps = value()?.parse()?,
            "--minimize-after" => minimize_after = Some(value()?.parse()?),
            other => bail!("unknown argument {other}"),
        }
    }
    let need = |name: &str| anyhow!("missing --{name}");
    Ok(Args {
        exe: exe.ok_or_else(|| need("exe"))?,
        title: title.ok_or_else(|| need("title"))?,
        pre: pre.ok_or_else(|| need("pre"))?,
        post: post.ok_or_else(|| need("post"))?,
        record: record.ok_or_else(|| need("record"))?,
        out: out.ok_or_else(|| need("out"))?,
        fps,
        minimize_after,
    })
}

#[cfg(windows)]
enum Event {
    State(RecState),
    Notice(Notice),
}

/// Shows toasts and forwards every notice to the example.
#[cfg(windows)]
struct Forward {
    toast: ToastNotifier,
    tx: Sender<Event>,
}

#[cfg(windows)]
impl Notifier for Forward {
    fn notify(&self, n: &Notice) {
        self.toast.notify(n);
        let _ = self.tx.send(Event::Notice(n.clone()));
    }
}

/// Prints events until one satisfies `pred` (returned) or `timeout` passes.
#[cfg(windows)]
fn wait_for<T>(
    rx: &Receiver<Event>,
    timeout: Duration,
    mut pred: impl FnMut(&Event) -> Option<T>,
) -> Option<T> {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(ev) => {
                match &ev {
                    Event::State(s) => println!("state: {s:?}"),
                    Event::Notice(n) => println!("notice: {}", n.text()),
                }
                if let Some(t) = pred(&ev) {
                    return Some(t);
                }
            }
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// Prints the sr-core/sr-win diagnostics to stderr.
#[cfg(windows)]
struct StderrLog;

#[cfg(windows)]
impl log::Log for StderrLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{} {}: {}", r.level(), r.target(), r.args());
        }
    }
    fn flush(&self) {}
}

#[cfg(windows)]
fn main() {
    if log::set_logger(&StderrLog).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    match run() {
        Ok(()) => println!("SMOKE OK"),
        Err(e) => {
            eprintln!("SMOKE FAILED: {e:#}");
            std::process::exit(1);
        }
    }
}

#[cfg(windows)]
fn run() -> Result<()> {
    let argv: Vec<String> = std::env::args().collect();
    if let [_, flag, file] = argv.as_slice() {
        if flag == "--verify" {
            let report = mf_check::check(std::path::Path::new(file))?;
            println!("media foundation: {report:?}");
            return Ok(());
        }
    }
    let a = parse_args()?;
    let preset = Preset {
        id: uuid::Uuid::new_v4(),
        name: "smoke".into(),
        target: PresetTarget::Window {
            exe_name: a.exe.clone(),
            title_contains: a.title.clone(),
        },
    };
    let settings = Settings {
        pre_roll_secs: a.pre,
        post_roll_secs: a.post,
        fps: a.fps,
        output_dir: a.out.clone(),
        active_preset: Some(preset.id),
        presets: vec![preset],
        ..Settings::default()
    };
    settings.validate()?;

    let (ev_tx, ev_rx) = channel();
    let state_tx = ev_tx.clone();
    let fps = a.fps;
    let deps = EngineDeps {
        capture: Box::new(move || Box::new(WgcCapture::new(fps))),
        encoder: Box::new(create_encoder),
        windows: Arc::new(WinWindowSystem),
        notifier: Arc::new(Forward {
            toast: ToastNotifier::new(POWERSHELL_APP_ID),
            tx: ev_tx,
        }),
        files: Box::new(StdFiles),
        now_local: Box::new(|| chrono::Local::now().naive_local()),
        on_state: Box::new(move |s| {
            let _ = state_tx.send(Event::State(s));
        }),
        on_settings: Box::new(|_| {}),
    };
    let (tx, engine) = spawn_engine(deps, settings);
    let result = drive(&a, &tx, &ev_rx);
    let _ = tx.send(Command::Shutdown);
    engine
        .join()
        .map_err(|_| anyhow!("engine thread panicked"))?;
    let path = result?;
    verify(
        &path,
        Duration::from_secs(a.pre as u64 + a.record + a.post as u64),
    )
}

/// Waits for Ready, pre-roll, records, stops and waits for the save.
#[cfg(windows)]
fn drive(a: &Args, tx: &Sender<Command>, rx: &Receiver<Event>) -> Result<PathBuf> {
    let ready = |e: &Event| matches!(e, Event::State(RecState::Ready)).then_some(());
    wait_for(rx, Duration::from_secs(10), ready)
        .ok_or_else(|| anyhow!("engine did not become Ready (window not found?)"))?;
    let window = bound_window(&a.exe, &a.title)?;

    println!("pre-roll {} s", a.pre);
    drain(rx, Duration::from_secs(a.pre as u64));
    println!("Start");
    tx.send(Command::Start)?;
    let record = Duration::from_secs(a.record);
    let minimized = match a.minimize_after.map(Duration::from_secs) {
        Some(m) if m < record => {
            drain(rx, m);
            println!("minimizing the window");
            show_window(window, false);
            drain(rx, record - m);
            true
        }
        _ => {
            drain(rx, record);
            false
        }
    };
    println!("Stop");
    tx.send(Command::Stop)?;
    let saved = wait_for(rx, Duration::from_secs(a.post as u64 + 15), |e| match e {
        Event::Notice(Notice::Saved(p)) => Some(Ok(p.clone())),
        Event::Notice(
            n @ (Notice::SaveFailed(_)
            | Notice::NoFrames
            | Notice::EncoderFailed
            | Notice::RecordingInterrupted(_)),
        ) => Some(Err(anyhow!("{}", n.text()))),
        _ => None,
    });
    if minimized {
        show_window(window, true);
    }
    saved.ok_or_else(|| anyhow!("no save notice in time"))?
}

/// Prints events for `d`.
#[cfg(windows)]
fn drain(rx: &Receiver<Event>, d: Duration) {
    wait_for::<()>(rx, d, |_| None);
}

#[cfg(windows)]
fn bound_window(exe: &str, title: &str) -> Result<WindowId> {
    match match_window(exe, title, &WinWindowSystem.list_windows()) {
        MatchResult::Unique(id) => Ok(id),
        other => bail!("window match: {other:?}"),
    }
}

/// Minimizes (`restore == false`) or restores the window.
#[cfg(windows)]
fn show_window(id: WindowId, restore: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_MINIMIZE, SW_RESTORE};
    let cmd = if restore { SW_RESTORE } else { SW_MINIMIZE };
    // SAFETY: ShowWindow tolerates stale handles (it just fails).
    let _ = unsafe { ShowWindow(HWND(id.0 as *mut _), cmd) };
}

/// Checks the file; `expected` is the nominal length (pre + record + post).
#[cfg(windows)]
fn verify(path: &std::path::Path, expected: Duration) -> Result<()> {
    println!("saved: {}", path.display());
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let summary = sr_core::summarize(&bytes).ok_or_else(|| anyhow!("not an fMP4 file"))?;
    println!("fmp4: {} bytes, {summary:?}", bytes.len());
    let mf = mf_check::check(path)?;
    println!("media foundation: {mf:?}");
    let duration = match mf.duration {
        Some(d) if !d.is_zero() => d,
        _ => bail!("Media Foundation does not know the duration"),
    };
    if mf.samples == 0 {
        bail!("Media Foundation decoded no frames");
    }
    // The pre-roll starts on a keyframe (1 s interval), so allow some slack.
    let slack = Duration::from_millis(1500);
    if duration.abs_diff(expected) > slack {
        bail!("duration {duration:?}, expected about {expected:?}");
    }
    if duration.abs_diff(mf.last_timestamp) > slack {
        bail!(
            "last frame at {:?}, duration {duration:?}",
            mf.last_timestamp
        );
    }
    Ok(())
}

/// Opens a file with Media Foundation's source reader (the parser used by
/// Movies & TV / Media Player) and decodes all video frames.
#[cfg(windows)]
mod mf_check {
    use anyhow::{Context, Result};
    use std::path::Path;
    use std::time::Duration;
    use windows::core::HSTRING;
    use windows::Win32::Media::MediaFoundation::{
        MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video, MFStartup,
        MFVideoFormat_NV12, MFSTARTUP_FULL, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_VERSION,
    };
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    #[derive(Debug)]
    pub struct MfReport {
        /// `MF_PD_DURATION` of the presentation descriptor, if the source knows it.
        pub duration: Option<Duration>,
        /// Decoded video frames.
        pub samples: u64,
        /// Timestamp of the last decoded frame.
        pub last_timestamp: Duration,
    }

    fn hns(v: i64) -> Duration {
        Duration::from_nanos(v.max(0) as u64 * 100)
    }

    pub fn check(path: &Path) -> Result<MfReport> {
        // SAFETY: plain COM/MF calls on this thread; out-pointers are locals.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_FULL).context("MFStartup")?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)
                .context("MFCreateSourceReaderFromURL")?;
            // Missing when the source cannot tell the length (e.g. no `mehd`).
            let duration = reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
                .ok()
                .and_then(|pd| u64::try_from(&pd).ok())
                .map(|v| hns(v as i64));

            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let mt = MFCreateMediaType()?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            reader
                .SetCurrentMediaType(stream, None, &mt)
                .context("decoded output type (NV12)")?;

            let (mut samples, mut last) = (0u64, 0i64);
            loop {
                let (mut flags, mut ts, mut sample) = (0u32, 0i64, None);
                reader
                    .ReadSample(
                        stream,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut ts),
                        Some(&mut sample),
                    )
                    .with_context(|| format!("ReadSample after {samples} frames"))?;
                if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                    anyhow::bail!("reader error after {samples} frames");
                }
                if sample.is_some() {
                    samples += 1;
                    last = ts;
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
            Ok(MfReport {
                duration,
                samples,
                last_timestamp: hns(last),
            })
        }
    }
}

/// The example is Windows-only; elsewhere it builds as an empty program.
#[cfg(not(windows))]
fn main() {}
