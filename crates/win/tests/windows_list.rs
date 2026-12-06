#![cfg(windows)]
//! Integration tests against real windows. A separate helper process
//! (`examples/test_window.rs`) opens a window with a unique title.
mod common;

use common::{find_titled, helper_exe, init_dpi, poll, unique_title, Helper};
use sr_core::platform::{WindowId, WindowSystem};
use sr_core::{match_window, MatchResult};
use sr_win::{watch_windows, WinWindowSystem};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
