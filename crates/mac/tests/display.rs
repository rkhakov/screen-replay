#![cfg(target_os = "macos")]
//! Integration tests for monitors and the display helpers, against the real
//! displays of this machine.
use objc2_core_graphics::{
    CGDisplayCopyDisplayMode, CGDisplayMode, CGGetActiveDisplayList, CGMainDisplayID,
};
use sr_core::platform::WindowSystem;
use sr_mac::{
    monitor_label, primary_work_area, ui_language_is_russian, work_area_of_device, MacWindowSystem,
};

/// False (with a note) when the machine shows no active display, e.g. a
/// sleeping display or a session without the window server.
fn has_active_display() -> bool {
    let mut n = 0u32;
    unsafe { CGGetActiveDisplayList(0, std::ptr::null_mut(), &mut n) };
    if n == 0 {
        eprintln!("skipped: no active display");
    }
    n > 0
}

#[test]
fn monitors_are_in_pixels() {
    if !has_active_display() {
        return;
    }
    let monitors = MacWindowSystem.monitors();
    assert!(!monitors.is_empty(), "no monitors");
    let main = CGMainDisplayID();
    let mode = CGDisplayCopyDisplayMode(main).expect("main display mode");
    let pixel_width = CGDisplayMode::pixel_width(Some(&mode));
    assert!(
        monitors.iter().any(|m| m.width as usize == pixel_width),
        "no monitor {pixel_width} px wide in {monitors:?}"
    );
    for m in &monitors {
        uuid::Uuid::parse_str(&m.device_name)
            .unwrap_or_else(|e| panic!("{} is not a UUID: {e}", m.device_name));
        assert!(m.width > 0 && m.height > 0, "{m:?}");
    }
}

/// AppKit is main-thread only; off it the NSScreen queries give up.
#[test]
fn screen_queries_off_main_thread_return_none() {
    for m in MacWindowSystem.monitors() {
        assert!(work_area_of_device(&m.device_name).is_none());
        assert!(monitor_label(&m.device_name).is_none());
    }
    let p = primary_work_area();
    assert!(p.w > 0 && p.h > 0, "empty primary work area: {p:?}");
}

#[test]
fn language_check_does_not_panic() {
    let _ = ui_language_is_russian();
}
