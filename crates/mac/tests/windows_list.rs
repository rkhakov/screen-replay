#![cfg(target_os = "macos")]
//! Window enumeration against the real windows of this session.
use sr_core::platform::WindowSystem;
use sr_mac::{window_pid, MacWindowSystem};

#[test]
fn own_windows_not_listed() {
    let own = std::process::id() as i32;
    for w in MacWindowSystem.list_windows() {
        assert!(!w.title.is_empty(), "untitled window listed: {w:?}");
        assert!(!w.exe_name.is_empty(), "no exe name: {w:?}");
        let pid = window_pid(w.id);
        assert_ne!(pid, Some(own), "own window listed: {w:?}");
        assert!(
            MacWindowSystem.is_alive(w.id),
            "listed but not alive: {w:?}"
        );
    }
}
