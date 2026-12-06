//! Diagnostics log: `screen-record.log` next to the settings file, appended
//! to, and moved to `screen-record.log.old` once it reaches [`MAX_LEN`].
//! Debug builds also echo every line to stderr.
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Size at which the log is rotated.
const MAX_LEN: u64 = 1024 * 1024;
const FILE_NAME: &str = "screen-record.log";

struct LogFile {
    path: PathBuf,
    file: Option<File>,
    len: u64,
}

impl LogFile {
    fn open(path: PathBuf) -> Self {
        let file = path
            .parent()
            .and_then(|d| std::fs::create_dir_all(d).ok())
            .and_then(|_| {
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .ok()
            });
        let len = file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .map_or(0, |m| m.len());
        LogFile { path, file, len }
    }

    fn write_line(&mut self, line: &str) {
        if self.len >= MAX_LEN {
            self.rotate();
        }
        if let Some(f) = self.file.as_mut() {
            if f.write_all(line.as_bytes()).is_ok() {
                self.len += line.len() as u64;
            }
        }
    }

    /// Moves the full log to `.old` (replacing an older one) and starts anew.
    fn rotate(&mut self) {
        self.file = None; // closed, so it can be renamed
        let old = old_path(&self.path);
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&self.path, &old);
        *self = LogFile::open(std::mem::take(&mut self.path));
    }
}

fn old_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".old");
    PathBuf::from(s)
}

struct Logger(Mutex<LogFile>);

impl log::Log for Logger {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }

    fn log(&self, r: &log::Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let line = format!(
            "{} {:<5} {}: {}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            r.level(),
            r.target(),
            r.args()
        );
        if cfg!(debug_assertions) {
            eprint!("{line}");
        }
        crate::state::lock(&self.0).write_line(&line);
    }

    fn flush(&self) {
        if let Some(f) = crate::state::lock(&self.0).file.as_mut() {
            let _ = f.flush();
        }
    }
}

/// Path of the log in the folder `dir` (the settings folder).
pub fn log_path(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/// Installs the file logger for the whole process; call once, first thing.
pub fn init(dir: &Path) {
    let logger = Logger(Mutex::new(LogFile::open(log_path(dir))));
    if log::set_logger(Box::leak(Box::new(logger))).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_and_rotates_at_limit() {
        let dir = std::env::temp_dir().join(format!("sr-log-test-{}", uuid::Uuid::new_v4()));
        let path = log_path(&dir);
        let mut log = LogFile::open(path.clone());
        log.write_line("first\n");
        drop(log);
        let mut log = LogFile::open(path.clone());
        assert_eq!(log.len, 6, "existing content is appended to");
        let big = "x".repeat(MAX_LEN as usize);
        log.write_line(&big);
        log.write_line("after\n");
        drop(log);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "after\n");
        let old = std::fs::read_to_string(old_path(&path)).unwrap();
        assert!(old.starts_with("first\nxxx") && old.len() == 6 + MAX_LEN as usize);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
