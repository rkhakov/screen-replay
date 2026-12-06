#![cfg(windows)]
//! Integration tests for the display helpers and sound assets, against the
//! real monitors of this machine.
mod common;

use common::{find_titled, init_dpi, poll, unique_title, Helper};
use sr_core::platform::WindowSystem;
use sr_win::{
    device_of_window, exclude_from_capture, primary_work_area, scale_of_device,
    work_area_of_device, WinWindowSystem,
};
use std::time::Duration;
use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
};

#[test]
fn primary_work_area_nonempty() {
    init_dpi();
    let r = primary_work_area();
    assert!(r.w > 0 && r.h > 0, "empty primary work area: {r:?}");
}

#[test]
fn work_area_of_each_monitor() {
    init_dpi();
    let monitors = WinWindowSystem.monitors();
    assert!(!monitors.is_empty());
    for m in monitors {
        let r = work_area_of_device(&m.device_name)
            .unwrap_or_else(|| panic!("no work area for {}", m.device_name));
        assert!(r.w > 0 && r.h > 0, "empty work area {r:?} for {m:?}");
        assert!(r.x >= m.x && r.y >= m.y, "{r:?} starts outside {m:?}");
        assert!(
            r.x as i64 + r.w as i64 <= m.x as i64 + m.width as i64
                && r.y as i64 + r.h as i64 <= m.y as i64 + m.height as i64,
            "{r:?} ends outside {m:?}"
        );
    }
    assert!(work_area_of_device(r"\\.\NO_SUCH_DISPLAY").is_none());
}

#[test]
fn device_of_test_window() {
    init_dpi();
    let (title, _) = unique_title();
    let _helper = Helper::spawn(&title);
    let found = poll(Duration::from_secs(5), || find_titled(&title))
        .expect("helper window not listed within 5 s");
    let device = device_of_window(found.id).expect("no device for the test window");
    let names: Vec<String> = WinWindowSystem
        .monitors()
        .into_iter()
        .map(|m| m.device_name)
        .collect();
    assert!(names.contains(&device), "{device} not in {names:?}");
}

#[test]
fn exclude_from_capture_on_test_window_succeeds() {
    init_dpi();
    // SetWindowDisplayAffinity only works on windows of the calling process,
    // so the window is created here rather than in the helper process.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("sr-test-exclude"),
            WS_POPUP,
            0,
            0,
            100,
            100,
            None,
            None,
            None,
            None,
        )
    }
    .expect("create test window");
    let ok = exclude_from_capture(hwnd.0 as isize);
    unsafe { DestroyWindow(hwnd) }.expect("destroy test window");
    assert!(ok, "SetWindowDisplayAffinity failed");
}

#[test]
fn wav_assets_valid() {
    for name in ["start.wav", "stop.wav"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join(name);
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(bytes.len() < 16 * 1024, "{name} is {} bytes", bytes.len());
        assert_eq!(&bytes[0..4], b"RIFF", "{name}");
        assert_eq!(&bytes[8..12], b"WAVE", "{name}");
    }
}

#[test]
fn scale_of_device_reasonable() {
    init_dpi();
    for m in WinWindowSystem.monitors() {
        let s = scale_of_device(&m.device_name);
        assert!((1.0..=4.0).contains(&s), "{}: scale {s}", m.device_name);
    }
}
