//! Display helpers that need AppKit's main thread (NSScreen). libtest runs
//! tests on worker threads, so this file has its own `main` (`harness =
//! false` in Cargo.toml) and panics on the first failure.
#[cfg(target_os = "macos")]
fn main() {
    use sr_core::platform::WindowSystem;
    use sr_mac::{
        monitor_label, primary_work_area, scale_of_device, work_area_of_device, MacWindowSystem,
    };

    let mut displays = 0u32;
    unsafe { objc2_core_graphics::CGGetActiveDisplayList(0, std::ptr::null_mut(), &mut displays) };
    if displays == 0 {
        eprintln!("display_main_thread: skipped, no active display");
        return;
    }
    let monitors = MacWindowSystem.monitors();
    assert!(!monitors.is_empty(), "no monitors");
    for m in &monitors {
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
        assert!(
            monitor_label(&m.device_name).is_some_and(|l| !l.is_empty()),
            "no label for {m:?}"
        );
    }
    assert!(work_area_of_device("00000000-0000-0000-0000-000000000000").is_none());
    let p = primary_work_area();
    assert!(p.w > 0 && p.h > 0, "empty primary work area: {p:?}");
    println!("display_main_thread: work_area_inside_monitor, monitor_labels ... ok");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
