//! OS-facing types and traits. Windows implementations live in `sr-win`;
//! test doubles in [`crate::fakes`] (feature `fakes`).
use crate::frame::{BgraFrame, Nv12Frame};
use crate::h264::{AvcConfig, EncodedSample};
use crate::notices::Notice;
use crate::settings::Rect;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

/// Capture could not start because the OS denied screen recording access.
#[derive(Debug)]
pub struct PermissionDenied;

impl std::fmt::Display for PermissionDenied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("screen recording permission denied")
    }
}

impl std::error::Error for PermissionDenied {}

/// Window handle (HWND).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowId(pub isize);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: WindowId,
    pub exe_name: String,
    pub title: String,
}

/// What a capture source records. `Region::rect` is relative to the monitor's top-left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureTarget {
    Window(WindowId),
    Monitor { device_name: String },
    Region { device_name: String, rect: Rect },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureEvent {
    Frame(BgraFrame),
    /// The captured item went away (window closed, monitor removed).
    Closed,
}

pub trait CaptureSource: Send {
    /// Starts delivering events to `sink` (from any thread) until [`stop`](Self::stop).
    fn start(
        &mut self,
        target: &CaptureTarget,
        cursor: bool,
        sink: Box<dyn FnMut(CaptureEvent) + Send>,
    ) -> anyhow::Result<()>;
    fn stop(&mut self);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderParams {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate: u32,
    pub keyframe_interval: Duration,
}

pub trait VideoEncoder: Send {
    fn encode(&mut self, f: &Nv12Frame, pts: Duration) -> anyhow::Result<Vec<EncodedSample>>;
    /// Available no later than the first returned sample.
    fn config(&self) -> Option<AvcConfig>;
    /// Asks for the next encoded frame to be a keyframe.
    fn request_keyframe(&mut self) {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    pub device_name: String,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
}

pub trait WindowSystem: Send + Sync {
    fn list_windows(&self) -> Vec<WindowInfo>;
    fn is_alive(&self, id: WindowId) -> bool;
    fn is_minimized(&self, id: WindowId) -> bool;
    fn monitors(&self) -> Vec<MonitorInfo>;
}

pub trait Notifier: Send + Sync {
    fn notify(&self, n: &Notice);
}

/// A file being written sequentially.
pub trait OutputFile: Write + Send {
    /// Flushes buffered data and makes everything written so far durable
    /// (survives a crash or power loss).
    fn sync(&mut self) -> io::Result<()>;
}

pub trait FileSink {
    /// Creates a new file; fails if it already exists.
    fn create(&self, path: &Path) -> io::Result<Box<dyn OutputFile>>;
}

/// Real file system: creates the parent folder, then the file (`create_new`).
#[derive(Debug, Clone, Copy, Default)]
pub struct StdFiles;

impl FileSink for StdFiles {
    fn create(&self, path: &Path) -> io::Result<Box<dyn OutputFile>> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let f = OpenOptions::new().write(true).create_new(true).open(path)?;
        Ok(Box::new(StdFile(io::BufWriter::new(f))))
    }
}

/// Buffered file whose `sync` is `flush` + `File::sync_data`.
struct StdFile(io::BufWriter<File>);

impl Write for StdFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        self.0.write_all(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl OutputFile for StdFile {
    fn sync(&mut self) -> io::Result<()> {
        self.0.flush()?;
        self.0.get_ref().sync_data()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn std_files_creates_folder_and_refuses_existing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("a.mp4");
        let mut w = StdFiles.create(&path).unwrap();
        w.write_all(b"abc").unwrap();
        w.sync().unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"abc",
            "synced data is in the file"
        );
        drop(w);
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        let err = StdFiles.create(&path).err().expect("must not overwrite");
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    }
}
