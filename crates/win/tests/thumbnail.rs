#![cfg(windows)]
//! Window snapshots against a real window from the `test_window` helper.
mod common;

use common::{find_titled, init_dpi, poll, unique_title, Helper};
use sr_core::platform::WindowId;
use sr_win::{window_thumbnail, WindowThumbnail};
use std::ffi::c_void;
use std::sync::mpsc;
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{IsHungAppWindow, IsIconic, ShowWindow, SW_MINIMIZE};

fn png_size(png: &[u8]) -> (u32, u32) {
    let reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .expect("valid PNG");
    let info = reader.info();
    (info.width, info.height)
}

fn hwnd(id: WindowId) -> HWND {
    HWND(id.0 as *mut c_void)
}

/// `window_thumbnail` on another thread, so a blocked call fails the test
/// instead of hanging it.
fn thumbnail_within(id: WindowId, timeout: Duration) -> Option<WindowThumbnail> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(window_thumbnail(id));
    });
    rx.recv_timeout(timeout)
        .expect("window_thumbnail did not return in time")
}

#[test]
fn snapshots_a_live_window() {
    init_dpi();
    let (title, _) = unique_title();
    let _helper = Helper::spawn(&title);
    let found = poll(Duration::from_secs(5), || find_titled(&title))
        .expect("helper window not listed within 5 s");

    let thumb = window_thumbnail(found.id).expect("live window yields a thumbnail");
    assert!(!thumb.minimized);
    let png = thumb.image_png.expect("live window yields a snapshot");
    let (w, h) = png_size(&png);
    assert!(w <= 320 && h <= 200, "snapshot is {w}x{h}");
    if let Some(png) = &thumb.icon_png {
        assert_eq!(png_size(png), (32, 32));
    }
}

#[test]
fn minimized_window_has_no_snapshot() {
    init_dpi();
    let (title, _) = unique_title();
    let _helper = Helper::spawn(&title);
    let found = poll(Duration::from_secs(5), || find_titled(&title))
        .expect("helper window not listed within 5 s");

    let _ = unsafe { ShowWindow(hwnd(found.id), SW_MINIMIZE) };
    poll(Duration::from_secs(5), || {
        unsafe { IsIconic(hwnd(found.id)) }.as_bool().then_some(())
    })
    .expect("helper window not minimized within 5 s");

    let thumb = window_thumbnail(found.id).expect("minimized window yields a thumbnail");
    assert!(thumb.minimized && thumb.image_png.is_none());
}

#[test]
fn hung_window_has_no_snapshot() {
    init_dpi();
    let (title, _) = unique_title();
    let _helper = Helper::spawn_hanging(&title);
    let found = poll(Duration::from_secs(5), || find_titled(&title))
        .expect("helper window not listed within 5 s");
    // Windows calls a window hung after 5 s without pumping messages.
    poll(Duration::from_secs(15), || {
        unsafe { IsHungAppWindow(hwnd(found.id)) }
            .as_bool()
            .then_some(())
    })
    .expect("helper window not reported hung within 15 s");

    let thumb =
        thumbnail_within(found.id, Duration::from_secs(5)).expect("hung window still exists");
    assert!(thumb.image_png.is_none());
}

#[test]
fn missing_window_yields_none() {
    assert!(window_thumbnail(WindowId(0x7fff_fff0)).is_none());
}
