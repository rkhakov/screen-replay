#![cfg(target_os = "macos")]
//! Integration tests for monitors and the display helpers, against the real
//! displays of this machine.
use objc2_core_graphics::{CGDisplayCopyDisplayMode, CGDisplayMode, CGMainDisplayID};
use sr_core::platform::WindowSystem;
use sr_mac::{
    monitor_label, primary_work_area, scale_of_device, ui_language_is_russian, work_area_of_device,
    MacWindowSystem,
};

#[test]
fn monitors_are_in_pixels() {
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
        assert!(
            monitor_label(&m.device_name).is_some_and(|l| !l.is_empty()),
            "no label for {m:?}"
        );
    }
}

#[test]
fn work_area_inside_monitor() {
    for m in MacWindowSystem.monitors() {
        let r = work_area_of_device(&m.device_name)
            .unwrap_or_else(|| panic!("no work area for {}", m.device_name));
        assert!(r.w > 0 && r.h > 0, "empty work area {r:?} for {m:?}");
        assert!(r.x >= m.x && r.y >= m.y, "{r:?} starts outside {m:?}");
        assert!(
            r.x as i64 + r.w as i64 <= m.x as i64 + m.width as i64
                && r.y as i64 + r.h as i64 <= m.y as i64 + m.height as i64,
            "{r:?} ends outside {m:?}"
        );
        assert!(scale_of_device(&m.device_name) >= 1.0);
    }
    assert!(work_area_of_device("00000000-0000-0000-0000-000000000000").is_none());
    let p = primary_work_area();
    assert!(p.w > 0 && p.h > 0, "empty primary work area: {p:?}");
}

#[test]
fn language_check_does_not_panic() {
    let _ = ui_language_is_russian();
}
