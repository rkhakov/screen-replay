//! Snapshots of windows and displays and icons of windows for the pickers.
//!
//! The snapshot comes from ScreenCaptureKit (`SCScreenshotManager`), which
//! needs the Screen Recording permission; the icon is the owning app's
//! `NSRunningApplication.icon`. Nothing here needs the main thread.
use crate::capture::{build_filter_spec, make_filter, snapshot_of};
use crate::windows_list::{window_pid, MacWindowSystem};
use objc2::rc::autoreleasepool;
use objc2::AnyThread;
use objc2_app_kit::{
    NSBitmapFormat, NSBitmapImageFileType, NSBitmapImageRep, NSCompositingOperation,
    NSDeviceRGBColorSpace, NSGraphicsContext, NSRunningApplication,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize};
use screencapturekit::screenshot_manager::{CGImageExt, SCScreenshotManager};
use screencapturekit::shareable_content::SCShareableContent;
use screencapturekit::stream::configuration::SCStreamConfiguration;
use sr_core::platform::{CaptureTarget, WindowId, WindowSystem};
use std::sync::mpsc;
use std::time::Duration;

/// Bounding box of a window snapshot, px.
const THUMB_MAX: (u32, u32) = (320, 200);
/// Icon side, px.
const ICON_SIZE: u32 = 32;
/// How long to wait for ScreenCaptureKit's screenshot.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(2);

/// Snapshot and icon of a window, both PNG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowThumbnail {
    /// Window contents fitted into 320×200; `None` when minimized, the
    /// snapshot failed or came out all black.
    pub image_png: Option<Vec<u8>>,
    /// 32×32 icon with alpha; `None` when the app has no icon.
    pub icon_png: Option<Vec<u8>>,
    pub minimized: bool,
}

/// Snapshot and icon of `id`, or `None` if the window no longer exists.
/// Blocks for up to 2 s.
pub fn window_thumbnail(id: WindowId) -> Option<WindowThumbnail> {
    if !MacWindowSystem.is_alive(id) {
        return None;
    }
    let minimized = MacWindowSystem.is_minimized(id);
    let icon_png = window_pid(id).and_then(app_icon_png);
    let image_png = if minimized {
        None
    } else {
        snapshot(CaptureTarget::Window(id))
    };
    Some(WindowThumbnail {
        image_png,
        icon_png,
        minimized,
    })
}

/// Snapshot of display `device_name` (a UUID), without this app's windows,
/// as PNG; `None` if it is not connected or the snapshot failed. Blocks for
/// up to 2 s.
pub fn monitor_thumbnail(device_name: &str) -> Option<Vec<u8>> {
    snapshot(CaptureTarget::Monitor {
        device_name: device_name.to_owned(),
    })
}

/// Largest size with the aspect of `w`×`h` inside `max_w`×`max_h`; never
/// upscales, each side at least 1.
fn fit_size(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let (w, h) = (w.max(1) as u64, h.max(1) as u64);
    let (max_w, max_h) = (max_w as u64, max_h as u64);
    let (fw, fh) = if w <= max_w && h <= max_h {
        (w, h)
    } else if w * max_h >= h * max_w {
        (max_w, h * max_w / w)
    } else {
        (w * max_h / h, max_h)
    };
    (fw.max(1) as u32, fh.max(1) as u32)
}

/// What `target` shows (for a display, without this app's windows) fitted
/// into [`THUMB_MAX`], as PNG; `None` on failure or an all-black result.
/// ScreenCaptureKit runs on a helper thread so that a stuck capture costs at
/// most [`SNAPSHOT_TIMEOUT`]; a late result is dropped with the thread.
fn snapshot(target: CaptureTarget) -> Option<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    let thread_target = target.clone();
    std::thread::Builder::new()
        .name("sr-mac-thumbnail".into())
        .spawn(move || {
            let _ = tx.send(capture_rgba(&thread_target));
        })
        .ok()?;
    let (rgba, w, h) = match rx.recv_timeout(SNAPSHOT_TIMEOUT) {
        Ok(Ok(image)) => image,
        Ok(Err(e)) => {
            log::debug!("{target:?} snapshot failed: {e}");
            return None;
        }
        Err(_) => {
            log::debug!("{target:?} snapshot timed out");
            return None;
        }
    };
    if is_all_black(&rgba) {
        return None;
    }
    rgba_to_png(&unpremultiply(rgba), w, h)
        .inspect_err(|e| log::debug!("{target:?} snapshot PNG: {e}"))
        .ok()
}

/// One screenshot of `target` fitted into [`THUMB_MAX`]: premultiplied RGBA
/// pixels and their size.
fn capture_rgba(target: &CaptureTarget) -> anyhow::Result<(Vec<u8>, u32, u32)> {
    let content = SCShareableContent::get().map_err(|e| anyhow::anyhow!("shareable: {e}"))?;
    let own_pid = std::process::id() as i32;
    let spec = build_filter_spec(target, own_pid, &snapshot_of(&content))?;
    let (filter, width, height) = make_filter(&spec, &content)?;
    let (width, height) = fit_size(width, height, THUMB_MAX.0, THUMB_MAX.1);
    let config = SCStreamConfiguration::new()
        .with_width(width)
        .with_height(height)
        .with_shows_cursor(false);
    let image = SCScreenshotManager::capture_image(&filter, &config)
        .map_err(|e| anyhow::anyhow!("screenshot: {e}"))?;
    let rgba = image
        .rgba_data()
        .map_err(|e| anyhow::anyhow!("pixels: {e}"))?;
    Ok((rgba, image.width() as u32, image.height() as u32))
}

/// True when every pixel's RGB is ≤ 8 (alpha ignored).
fn is_all_black(rgba: &[u8]) -> bool {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .all(|p| p[0] <= 8 && p[1] <= 8 && p[2] <= 8)
}

/// Straight alpha from premultiplied RGBA (PNG stores straight alpha).
fn unpremultiply(mut rgba: Vec<u8>) -> Vec<u8> {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = (*c as u32 * 255 / a).min(255) as u8;
            }
        }
    }
    rgba
}

fn rgba_to_png(rgba: &[u8], w: u32, h: u32) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        rgba.len() == w as usize * h as usize * 4,
        "pixel buffer does not match {w}x{h}"
    );
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(out)
}

/// The icon of the app with `pid`, drawn at 32×32 into a bitmap rep, as PNG.
fn app_icon_png(pid: i32) -> Option<Vec<u8>> {
    autoreleasepool(|_| {
        let icon = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?.icon()?;
        let side = ICON_SIZE as isize;
        // SAFETY: null planes make the rep allocate its own pixel buffer.
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bitmapFormat_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                side,
                side,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                NSBitmapFormat(0),
                0,
                0,
            )
        }?;
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        let rect = NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(ICON_SIZE as f64, ICON_SIZE as f64),
        );
        // The current context is per thread; restore the previous one.
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        icon.drawInRect_fromRect_operation_fraction(
            rect,
            NSRect::ZERO,
            NSCompositingOperation::Copy,
            1.0,
        );
        context.flushGraphics();
        NSGraphicsContext::restoreGraphicsState_class();
        // SAFETY: an empty properties dictionary.
        let png = unsafe {
            rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
        }?;
        Some(png.to_vec())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_keeps_aspect_and_never_upscales() {
        assert_eq!(fit_size(1600, 1000, 320, 200), (320, 200));
        assert_eq!(fit_size(1000, 1000, 320, 200), (200, 200));
        assert_eq!(fit_size(3200, 100, 320, 200), (320, 10));
        assert_eq!(fit_size(100, 50, 320, 200), (100, 50));
    }

    #[test]
    fn unpremultiply_restores_straight_alpha() {
        assert_eq!(
            unpremultiply(vec![64, 32, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0]),
            vec![127, 63, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0]
        );
    }
}
