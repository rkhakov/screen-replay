#![cfg(target_os = "macos")]
//! Window snapshots against a real Finder window. Needs the Screen Recording
//! permission and an awake display, so it is ignored by default.
use sr_core::platform::{WindowId, WindowSystem};
use sr_mac::{window_thumbnail, MacWindowSystem};
use std::time::{Duration, Instant};

fn finder_window() -> Option<WindowId> {
    let find = || {
        MacWindowSystem
            .list_windows()
            .into_iter()
            .find(|w| w.exe_name == "Finder")
            .map(|w| w.id)
    };
    if let Some(id) = find() {
        return Some(id);
    }
    let home = std::env::var("HOME").ok()?;
    std::process::Command::new("open")
        .args(["-a", "Finder", &home])
        .status()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(id) = find() {
            return Some(id);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}

fn png_width(png: &[u8]) -> u32 {
    png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .expect("valid PNG")
        .info()
        .width
}

#[test]
#[ignore = "needs the Screen Recording permission and an awake display"]
fn thumbnail_of_finder_window() {
    let id = finder_window().expect("a Finder window");
    let t = window_thumbnail(id).expect("window alive");
    assert!(!t.minimized);
    let image = t.image_png.expect("snapshot");
    assert!(png_width(&image) <= 320, "width {}", png_width(&image));
    let icon = t.icon_png.expect("icon");
    assert_eq!(png_width(&icon), 32);
}
