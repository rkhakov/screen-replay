//! Integration tests against real windows. A separate helper process
//! (`examples/test_window.rs`) opens a window with a unique title.
use sr_core::platform::{WindowId, WindowInfo, WindowSystem};
use sr_core::{match_window, MatchResult};
use sr_win::{watch_windows, WinWindowSystem};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, Instant};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

/// The app is Per-Monitor-V2 aware via its manifest; tests opt in once here so
/// monitor sizes are physical pixels. The library itself never changes it.
fn init_dpi() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    });
}

/// Path to `test_window.exe`. `cargo test` builds examples into
/// `target/<profile>/examples`, an ancestor of the test binary (whose own
/// location depends on cargo's build-dir layout). A filtered run
/// (`--test windows_list`) may not have built it; then it is built into a
/// separate target dir (to avoid waiting on the lock of the running cargo).
fn helper_exe() -> PathBuf {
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
struct Helper(Child);

impl Helper {
    fn spawn(title: &str) -> Helper {
        Helper(
            Command::new(helper_exe())
                .arg(title)
                .spawn()
                .expect("spawn test_window"),
        )
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn poll<T>(timeout: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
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

fn unique_title() -> (String, String) {
    let id = uuid::Uuid::new_v4().to_string();
    (format!("sr-test-{id}"), id)
}

fn find_titled(title: &str) -> Option<WindowInfo> {
    WinWindowSystem
        .list_windows()
        .into_iter()
        .find(|w| w.title == title)
}

#[test]
fn finds_own_test_window() {
    init_dpi();
    let (title, id) = unique_title();
    let _helper = Helper::spawn(&title);

    let found = poll(Duration::from_secs(5), || find_titled(&title))
        .expect("helper window not listed within 5 s");
    assert_eq!(found.exe_name.to_lowercase(), "test_window.exe");

    let ws = WinWindowSystem;
    let all = ws.list_windows();
    assert!(all
        .iter()
        .all(|w| !w.exe_name.is_empty() && !w.title.is_empty()));
    assert_eq!(
        match_window("test_window.exe", &id, &all),
        MatchResult::Unique(found.id)
    );
    assert!(ws.is_alive(found.id));
    assert!(!ws.is_minimized(found.id));
}

#[test]
fn closed_window_is_not_alive() {
    let (title, _) = unique_title();
    let helper = Helper::spawn(&title);
    let found = poll(Duration::from_secs(5), || find_titled(&title))
        .expect("helper window not listed within 5 s");
    drop(helper);
    let ws = WinWindowSystem;
    assert!(
        poll(Duration::from_secs(5), || (!ws.is_alive(found.id))
            .then_some(()))
        .is_some(),
        "window still alive after the helper was killed"
    );
    assert!(!ws.is_alive(WindowId(0)));
}

#[test]
fn watch_fires_on_new_window() {
    let (title, _) = unique_title();
    // Set only by a callback that runs once the new window exists, so stray
    // desktop events before the helper starts cannot satisfy the test.
    let seen = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(Mutex::new(0u32));
    let handle = {
        let (seen, calls, title) = (seen.clone(), calls.clone(), title.clone());
        watch_windows(move || {
            *calls.lock().unwrap() += 1;
            if find_titled(&title).is_some() {
                seen.store(true, Ordering::SeqCst);
            }
        })
        .expect("watch_windows")
    };
    let helper_exe = helper_exe(); // build (if needed) before timing
    let _helper = Helper(Command::new(helper_exe).arg(&title).spawn().unwrap());
    let fired = poll(Duration::from_secs(2), || {
        seen.load(Ordering::SeqCst).then_some(())
    });
    assert!(
        fired.is_some(),
        "on_change not called within 2 s (calls: {})",
        *calls.lock().unwrap()
    );
    drop(handle); // must unhook and join without hanging
}

#[test]
fn watch_fires_when_window_process_is_killed() {
    let (title, _) = unique_title();
    let fired = Arc::new(AtomicBool::new(false));
    let handle = {
        let fired = fired.clone();
        watch_windows(move || fired.store(true, Ordering::SeqCst)).expect("watch_windows")
    };
    let mut helper = Helper::spawn(&title);
    poll(Duration::from_secs(5), || find_titled(&title)).expect("helper window not listed");
    // Let the debounce window of the "shown" call pass, then reset.
    std::thread::sleep(Duration::from_millis(400));
    fired.store(false, Ordering::SeqCst);
    helper.0.kill().expect("kill helper");
    let _ = helper.0.wait();
    let ok = poll(Duration::from_secs(5), || {
        fired.load(Ordering::SeqCst).then_some(())
    });
    assert!(
        ok.is_some(),
        "on_change not called within 5 s after the window's process was killed"
    );
    drop(handle);
}

#[test]
fn monitors_nonempty() {
    init_dpi();
    let ms = WinWindowSystem.monitors();
    assert!(!ms.is_empty(), "no monitors");
    assert!(ms.iter().any(|m| m.width > 0 && m.height > 0), "{ms:?}");
    assert!(
        ms.iter().all(|m| m.device_name.starts_with(r"\\.\DISPLAY")),
        "{ms:?}"
    );
}
