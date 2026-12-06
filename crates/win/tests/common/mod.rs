//! Shared helpers for integration tests: the `test_window` helper process
//! (`examples/test_window.rs`), polling and DPI setup.
#![allow(dead_code)] // each test crate uses a different subset

use sr_core::platform::{WindowInfo, WindowSystem};
use sr_win::WinWindowSystem;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{Once, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

/// The app is Per-Monitor-V2 aware via its manifest; tests opt in once here so
/// monitor sizes are physical pixels. The library itself never changes it.
pub fn init_dpi() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    });
}

/// Path to `test_window.exe`. `cargo test` builds examples into
/// `target/<profile>/examples`, an ancestor of the test binary (whose own
/// location depends on cargo's build-dir layout). A filtered run
/// (`--test <name>`) may not have built it; then it is built into a
/// separate target dir (to avoid waiting on the lock of the running cargo).
pub fn helper_exe() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let exe = std::env::current_exe().unwrap();
        let mut target_root = None;
        for dir in exe.ancestors().skip(1) {
            let built = dir.join("examples").join("test_window.exe");
            if built.exists() {
                return built;
            }
            if target_root.is_none() && dir.join("CACHEDIR.TAG").exists() {
                target_root = Some(dir.to_path_buf());
            }
        }
        let target_root = target_root.expect("test binary is not inside a cargo target dir");
        let target_dir = target_root.join("sr-win-test-helper");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let status = Command::new(cargo)
            .args([
                "build",
                "--example",
                "test_window",
                "-p",
                "sr-win",
                "--target-dir",
            ])
            .arg(&target_dir)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .status()
            .expect("failed to run cargo to build the test_window helper");
        assert!(status.success(), "building the test_window helper failed");
        let path = target_dir
            .join("debug")
            .join("examples")
            .join("test_window.exe");
        assert!(
            path.exists(),
            "test_window helper missing at {}",
            path.display()
        );
        path
    })
    .clone()
}

/// Kills the helper process when dropped.
pub struct Helper(pub Child);

impl Helper {
    pub fn spawn(title: &str) -> Helper {
        Helper(
            Command::new(helper_exe())
                .arg(title)
                .spawn()
                .expect("spawn test_window"),
        )
    }

    /// A helper whose window stops pumping messages after half a second.
    pub fn spawn_hanging(title: &str) -> Helper {
        Helper(
            Command::new(helper_exe())
                .args([title, "--hang"])
                .spawn()
                .expect("spawn test_window --hang"),
        )
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn poll<T>(timeout: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = f() {
            return Some(v);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn unique_title() -> (String, String) {
    let id = uuid::Uuid::new_v4().to_string();
    (format!("sr-test-{id}"), id)
}

pub fn find_titled(title: &str) -> Option<WindowInfo> {
    WinWindowSystem
        .list_windows()
        .into_iter()
        .find(|w| w.title == title)
}
