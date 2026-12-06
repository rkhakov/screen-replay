//! Window snapshots against a real window from the `test_window` helper.
mod common;

use common::{find_titled, init_dpi, poll, unique_title, Helper};
use sr_core::platform::WindowId;
use sr_win::window_thumbnail;
use std::time::Duration;

fn png_size(png: &[u8]) -> (u32, u32) {
    let reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .expect("valid PNG");
    let info = reader.info();
    (info.width, info.height)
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
    if let Some(png) = &thumb.image_png {
        let (w, h) = png_size(png);
        assert!(w <= 320 && h <= 200, "snapshot is {w}x{h}");
    }
    if let Some(png) = &thumb.icon_png {
        assert_eq!(png_size(png), (32, 32));
    }
}

#[test]
fn missing_window_yields_none() {
    assert!(window_thumbnail(WindowId(0x7fff_fff0)).is_none());
}
