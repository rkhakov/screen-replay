//! Test doubles for the platform traits (feature `fakes`).
use crate::frame::Nv12Frame;
use crate::h264::{AvcConfig, EncodedSample};
use crate::notices::Notice;
use crate::platform::{
    CaptureEvent, CaptureSource, CaptureTarget, EncoderParams, FileSink, MonitorInfo, Notifier,
    OutputFile, PermissionDenied, VideoEncoder, WindowId, WindowInfo, WindowSystem,
};
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Mutable window/monitor list with per-window minimized/dead flags.
#[derive(Default)]
pub struct FakeWindows {
    windows: Mutex<Vec<WindowInfo>>,
    minimized: Mutex<HashSet<WindowId>>,
    dead: Mutex<HashSet<WindowId>>,
    monitors: Mutex<Vec<MonitorInfo>>,
}

impl FakeWindows {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set_windows(&self, w: Vec<WindowInfo>) {
        *self.windows.lock().unwrap() = w;
    }
    pub fn add_window(&self, w: WindowInfo) {
        self.windows.lock().unwrap().push(w);
    }
    pub fn set_title(&self, id: WindowId, title: &str) {
        for w in self.windows.lock().unwrap().iter_mut() {
            if w.id == id {
                w.title = title.to_string();
            }
        }
    }
    pub fn set_minimized(&self, id: WindowId, on: bool) {
        let mut m = self.minimized.lock().unwrap();
        if on {
            m.insert(id);
        } else {
            m.remove(&id);
        }
    }
    pub fn set_alive(&self, id: WindowId, alive: bool) {
        let mut d = self.dead.lock().unwrap();
        if alive {
            d.remove(&id);
        } else {
            d.insert(id);
        }
    }
    pub fn set_monitors(&self, m: Vec<MonitorInfo>) {
        *self.monitors.lock().unwrap() = m;
    }
}

impl WindowSystem for FakeWindows {
    fn list_windows(&self) -> Vec<WindowInfo> {
        let dead = self.dead.lock().unwrap();
        let w = self.windows.lock().unwrap();
        w.iter()
            .filter(|w| !dead.contains(&w.id))
            .cloned()
            .collect()
    }
    fn is_alive(&self, id: WindowId) -> bool {
        !self.dead.lock().unwrap().contains(&id)
    }
    fn is_minimized(&self, id: WindowId) -> bool {
        self.minimized.lock().unwrap().contains(&id)
    }
    fn monitors(&self) -> Vec<MonitorInfo> {
        self.monitors.lock().unwrap().clone()
    }
}

/// Shared observable state of all [`FakeCapture`]s made by one factory.
#[derive(Default)]
pub struct FakeCaptureState {
    pub running: bool,
    pub starts: usize,
    pub target: Option<CaptureTarget>,
    pub cursor: bool,
    /// While set, `start` fails with [`PermissionDenied`].
    pub deny_permission: bool,
    /// Sink of the running capture; tests usually feed frames via `Engine::handle` instead.
    pub sink: Option<Box<dyn FnMut(CaptureEvent) + Send>>,
}

pub struct FakeCapture {
    state: Arc<Mutex<FakeCaptureState>>,
}

impl FakeCapture {
    pub fn new(state: Arc<Mutex<FakeCaptureState>>) -> Self {
        Self { state }
    }
}

impl CaptureSource for FakeCapture {
    fn start(
        &mut self,
        target: &CaptureTarget,
        cursor: bool,
        sink: Box<dyn FnMut(CaptureEvent) + Send>,
    ) -> anyhow::Result<()> {
        let mut s = self.state.lock().unwrap();
        if s.deny_permission {
            return Err(anyhow::Error::new(PermissionDenied));
        }
        s.running = true;
        s.starts += 1;
        s.target = Some(target.clone());
        s.cursor = cursor;
        s.sink = Some(sink);
        Ok(())
    }
    fn stop(&mut self) {
        let mut s = self.state.lock().unwrap();
        s.running = false;
        s.sink = None;
    }
}

/// What every [`FakeEncoder`] made by one factory has seen.
#[derive(Default, Debug)]
pub struct FakeEncoderLog {
    pub params: Vec<EncoderParams>,
    /// (width, height) of every encoded frame.
    pub frames: Vec<(u32, u32)>,
    pub keyframe_requests: usize,
    /// While set, `encode` returns no samples (simulates a stalled encoder).
    pub stalled: bool,
    /// While set, `encode` returns an error.
    pub fail: bool,
    /// While set, [`FakeEncoder::create`] fails.
    pub fail_create: bool,
    /// Calls of [`FakeEncoder::create`].
    pub create_attempts: usize,
}

/// One sample per frame; keyframe on the first frame, every `fps` frames and on request.
pub struct FakeEncoder {
    params: EncoderParams,
    log: Arc<Mutex<FakeEncoderLog>>,
    count: u64,
    force_key: bool,
}

impl FakeEncoder {
    /// Encoder factory body: counts the attempt and fails while `fail_create` is set.
    pub fn create(
        params: &EncoderParams,
        log: Arc<Mutex<FakeEncoderLog>>,
    ) -> anyhow::Result<Box<dyn VideoEncoder>> {
        let mut l = log.lock().unwrap();
        l.create_attempts += 1;
        if l.fail_create {
            anyhow::bail!("fake encoder unavailable");
        }
        drop(l);
        Ok(Box::new(FakeEncoder::new(params, log)))
    }

    pub fn new(params: &EncoderParams, log: Arc<Mutex<FakeEncoderLog>>) -> Self {
        log.lock().unwrap().params.push(params.clone());
        Self {
            params: params.clone(),
            log,
            count: 0,
            force_key: false,
        }
    }
}

impl VideoEncoder for FakeEncoder {
    fn encode(&mut self, f: &Nv12Frame, pts: Duration) -> anyhow::Result<Vec<EncodedSample>> {
        let mut log = self.log.lock().unwrap();
        log.frames.push((f.width, f.height));
        if log.fail {
            anyhow::bail!("fake encoder failure");
        }
        if log.stalled {
            return Ok(Vec::new());
        }
        drop(log);
        let keyframe = self.force_key || self.count.is_multiple_of(self.params.fps as u64);
        self.force_key = false;
        self.count += 1;
        Ok(vec![EncodedSample {
            pts,
            duration: Duration::from_secs(1) / self.params.fps,
            keyframe,
            data: vec![0, 0, 0, 2, if keyframe { 0x65 } else { 0x41 }, 0x88],
        }])
    }
    fn config(&self) -> Option<AvcConfig> {
        Some(AvcConfig {
            sps: vec![0x67, 0x42, 0xC0, 0x1E],
            pps: vec![0x68, 0xCE, 0x3C, 0x80],
            width: self.params.width,
            height: self.params.height,
        })
    }
    fn request_keyframe(&mut self) {
        self.log.lock().unwrap().keyframe_requests += 1;
        self.force_key = true;
    }
}

#[derive(Default)]
pub struct RecordingNotifier {
    pub notices: Mutex<Vec<Notice>>,
}

impl RecordingNotifier {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn all(&self) -> Vec<Notice> {
        self.notices.lock().unwrap().clone()
    }
    /// Returns and clears the recorded notices.
    pub fn take(&self) -> Vec<Notice> {
        std::mem::take(&mut *self.notices.lock().unwrap())
    }
}

impl Notifier for RecordingNotifier {
    fn notify(&self, n: &Notice) {
        self.notices.lock().unwrap().push(n.clone());
    }
}

type FileMap = HashMap<PathBuf, Arc<Mutex<Vec<u8>>>>;

/// In-memory files. In fail mode `create` returns an error. Clones share state.
#[derive(Clone, Default)]
pub struct MemFiles {
    pub files: Arc<Mutex<FileMap>>,
    fail: Arc<AtomicBool>,
    syncs: Arc<AtomicUsize>,
}

impl MemFiles {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set_fail(&self, fail: bool) {
        self.fail.store(fail, Ordering::SeqCst);
    }
    pub fn paths(&self) -> Vec<PathBuf> {
        let mut p: Vec<PathBuf> = self.files.lock().unwrap().keys().cloned().collect();
        p.sort();
        p
    }
    /// Calls of [`OutputFile::sync`] on all files.
    pub fn syncs(&self) -> usize {
        self.syncs.load(Ordering::SeqCst)
    }
    pub fn bytes(&self, path: &Path) -> Option<Vec<u8>> {
        let files = self.files.lock().unwrap();
        files.get(path).map(|b| b.lock().unwrap().clone())
    }
}

struct MemWriter(Arc<Mutex<Vec<u8>>>, Arc<AtomicUsize>);

impl OutputFile for MemWriter {
    fn sync(&mut self) -> io::Result<()> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

impl Write for MemWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl FileSink for MemFiles {
    fn create(&self, path: &Path) -> io::Result<Box<dyn OutputFile>> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(io::Error::other("disk unavailable"));
        }
        let mut files = self.files.lock().unwrap();
        if files.contains_key(path) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "file exists"));
        }
        let buf = Arc::new(Mutex::new(Vec::new()));
        files.insert(path.to_path_buf(), buf.clone());
        Ok(Box::new(MemWriter(buf, self.syncs.clone())))
    }
}
