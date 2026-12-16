//! Snapshots of top-level windows and monitors and icons of windows for the
//! pickers.
use sr_core::platform::WindowId;
use std::ffi::c_void;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC,
    SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HALFTONE, HBITMAP, HDC, HGDIOBJ, ROP_CODE, SRCCOPY,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    DrawIconEx, GetClassLongPtrW, GetWindowRect, IsHungAppWindow, IsIconic, IsWindow,
    SendMessageTimeoutW, DI_NORMAL, GCLP_HICON, GCLP_HICONSM, HICON, ICON_BIG, ICON_SMALL,
    ICON_SMALL2, PW_RENDERFULLCONTENT, SMTO_ABORTIFHUNG, WM_GETICON,
};

/// Bounding box of a window snapshot, physical px.
const THUMB_MAX: (u32, u32) = (320, 200);
/// Icon side, px.
const ICON_SIZE: u32 = 32;
/// `WM_GETICON` timeout for a hung window, ms.
const ICON_TIMEOUT_MS: u32 = 100;

/// Snapshot and icon of a window, both PNG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowThumbnail {
    /// Window contents fitted into 320×200; `None` when minimized, hung, the
    /// snapshot failed or came out all black.
    pub image_png: Option<Vec<u8>>,
    /// 32×32 icon with alpha; `None` when the window has no icon.
    pub icon_png: Option<Vec<u8>>,
    pub minimized: bool,
}

/// Snapshot and icon of `id`, or `None` if the window no longer exists.
pub fn window_thumbnail(id: WindowId) -> Option<WindowThumbnail> {
    let hwnd = HWND(id.0 as *mut c_void);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return None;
    }
    let minimized = unsafe { IsIconic(hwnd) }.as_bool();
    let icon_png = window_icon(hwnd).and_then(render_icon);
    let image_png = if minimized { None } else { snapshot(hwnd) };
    Some(WindowThumbnail {
        image_png,
        icon_png,
        minimized,
    })
}

/// Snapshot of the monitor with GDI device name `device_name`, as PNG; `None`
/// if it is not connected or the snapshot failed.
pub fn monitor_thumbnail(device_name: &str) -> Option<Vec<u8>> {
    let m = crate::monitors::monitors()
        .into_iter()
        .find(|m| m.device_name == device_name)?;
    let (tw, th) = fit_size(m.width, m.height, THUMB_MAX.0, THUMB_MAX.1);
    let thumb = Canvas::new(tw as i32, th as i32)?;
    let screen = unsafe { GetDC(None) };
    if screen.is_invalid() {
        return None;
    }
    let blitted = unsafe {
        SetStretchBltMode(thumb.dc, HALFTONE);
        let _ = SetBrushOrgEx(thumb.dc, 0, 0, None);
        // CAPTUREBLT: include layered windows, as a recording does.
        let ok = StretchBlt(
            thumb.dc,
            0,
            0,
            tw as i32,
            th as i32,
            Some(screen),
            m.x,
            m.y,
            m.width as i32,
            m.height as i32,
            ROP_CODE(SRCCOPY.0 | CAPTUREBLT.0),
        );
        ReleaseDC(None, screen);
        ok
    };
    if !blitted.as_bool() {
        return None;
    }
    let pixels = thumb.pixels();
    if is_all_black(&pixels) {
        return None;
    }
    bgra_to_png(&pixels, tw, th).ok()
}

/// Largest size with the aspect of `w`×`h` inside `max_w`×`max_h`; never
/// upscales, each side at least 1.
pub fn fit_size(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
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

/// True when every pixel's RGB is ≤ 8 (BGRA input, alpha ignored).
pub fn is_all_black(bgra: &[u8]) -> bool {
    let (pixels, _) = bgra.as_chunks::<4>();
    pixels
        .iter()
        .all(|&[b, g, r, _]| b <= 8 && g <= 8 && r <= 8)
}

/// Encodes top-down BGRA pixels as an opaque RGBA PNG: alpha is forced to
/// 255 (GDI leaves it undefined in window snapshots).
pub fn bgra_to_png(bgra: &[u8], w: u32, h: u32) -> anyhow::Result<Vec<u8>> {
    encode_png(bgra, w, h, false)
}

/// Like [`bgra_to_png`] but keeps the alpha channel (icons).
fn bgra_to_png_with_alpha(bgra: &[u8], w: u32, h: u32) -> anyhow::Result<Vec<u8>> {
    encode_png(bgra, w, h, true)
}

fn encode_png(bgra: &[u8], w: u32, h: u32, keep_alpha: bool) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        bgra.len() == w as usize * h as usize * 4,
        "pixel buffer does not match {w}x{h}"
    );
    let (pixels, _) = bgra.as_chunks::<4>();
    let rgba: Vec<u8> = pixels
        .iter()
        .flat_map(|&[b, g, r, a]| [r, g, b, if keep_alpha { a } else { 255 }])
        .collect();
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgba)?;
    writer.finish()?;
    Ok(out)
}

/// Straight-alpha BGRA from the same image drawn over black and over white:
/// alpha = 255 − (white − black), colour = black / alpha. Works for alpha
/// icons and for old mask-only ones alike.
fn alpha_from_black_white(black: &[u8], white: &[u8]) -> Vec<u8> {
    let (black, _) = black.as_chunks::<4>();
    let (white, _) = white.as_chunks::<4>();
    black
        .iter()
        .zip(white)
        .flat_map(|(b, w)| {
            let spread = (0..3).map(|i| w[i].saturating_sub(b[i])).max().unwrap_or(0);
            let a = 255 - spread;
            if a == 0 {
                return [0, 0, 0, 0];
            }
            let un = |c: u8| (c as u32 * 255 / a as u32).min(255) as u8;
            [un(b[0]), un(b[1]), un(b[2]), a]
        })
        .collect()
}

/// A memory DC with a selected top-down 32bpp DIB section; releases both on
/// drop.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Canvas {
    fn new(w: i32, h: i32) -> Option<Canvas> {
        if w <= 0 || h <= 0 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return None;
            }
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(b) if !bits.is_null() => b,
                Ok(b) => {
                    let _ = DeleteObject(b.into());
                    let _ = DeleteDC(dc);
                    return None;
                }
                Err(_) => {
                    let _ = DeleteDC(dc);
                    return None;
                }
            };
            let old = SelectObject(dc, bitmap.into());
            Some(Canvas {
                dc,
                bitmap,
                old,
                bits: bits as *mut u8,
                w,
                h,
            })
        }
    }

    fn len(&self) -> usize {
        self.w as usize * self.h as usize * 4
    }

    fn fill(&mut self, byte: u8) {
        unsafe {
            let _ = GdiFlush();
            std::ptr::write_bytes(self.bits, byte, self.len());
        }
    }

    /// Copy of the pixels, BGRA top-down.
    fn pixels(&self) -> Vec<u8> {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts(self.bits, self.len()).to_vec()
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// The window's icon: `WM_GETICON` (big, small2, small), then the class icons.
fn window_icon(hwnd: HWND) -> Option<HICON> {
    for kind in [ICON_BIG, ICON_SMALL2, ICON_SMALL] {
        let mut result = 0usize;
        let ok = unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                ICON_TIMEOUT_MS,
                Some(&mut result),
            )
        };
        if ok.0 != 0 && result != 0 {
            return Some(HICON(result as *mut c_void));
        }
    }
    [GCLP_HICON, GCLP_HICONSM]
        .into_iter()
        .map(|index| unsafe { GetClassLongPtrW(hwnd, index) })
        .find(|&h| h != 0)
        .map(|h| HICON(h as *mut c_void))
}

/// `icon` drawn at 32×32 as a PNG with alpha.
fn render_icon(icon: HICON) -> Option<Vec<u8>> {
    let size = ICON_SIZE as i32;
    let over = |background: u8| -> Option<Vec<u8>> {
        let mut canvas = Canvas::new(size, size)?;
        canvas.fill(background);
        unsafe { DrawIconEx(canvas.dc, 0, 0, icon, size, size, 0, None, DI_NORMAL) }.ok()?;
        Some(canvas.pixels())
    };
    let black = over(0)?;
    let white = over(255)?;
    bgra_to_png_with_alpha(
        &alpha_from_black_white(&black, &white),
        ICON_SIZE,
        ICON_SIZE,
    )
    .ok()
}

/// The window contents (without the invisible resize border) fitted into
/// 320×200, opaque; `None` on failure or an all-black result, and for a hung
/// window (`PrintWindow` would wait on it).
fn snapshot(hwnd: HWND) -> Option<Vec<u8>> {
    if unsafe { IsHungAppWindow(hwnd) }.as_bool() {
        return None;
    }
    let mut window = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut window) }.ok()?;
    let (ww, wh) = (window.right - window.left, window.bottom - window.top);
    let full = Canvas::new(ww, wh)?;
    let printed = unsafe { PrintWindow(hwnd, full.dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)) };
    if !printed.as_bool() {
        return None;
    }
    let crop = visible_frame(hwnd, &window).unwrap_or(RECT {
        left: 0,
        top: 0,
        right: ww,
        bottom: wh,
    });
    let (cw, ch) = (crop.right - crop.left, crop.bottom - crop.top);
    let (tw, th) = fit_size(cw as u32, ch as u32, THUMB_MAX.0, THUMB_MAX.1);
    let thumb = Canvas::new(tw as i32, th as i32)?;
    let blitted = unsafe {
        SetStretchBltMode(thumb.dc, HALFTONE);
        let _ = SetBrushOrgEx(thumb.dc, 0, 0, None);
        StretchBlt(
            thumb.dc,
            0,
            0,
            tw as i32,
            th as i32,
            Some(full.dc),
            crop.left,
            crop.top,
            cw,
            ch,
            SRCCOPY,
        )
    };
    if !blitted.as_bool() {
        return None;
    }
    let pixels = thumb.pixels();
    if is_all_black(&pixels) {
        return None;
    }
    bgra_to_png(&pixels, tw, th).ok()
}

/// `DWMWA_EXTENDED_FRAME_BOUNDS` relative to `window`, clipped to it; `None`
/// when unavailable or empty.
fn visible_frame(hwnd: HWND, window: &RECT) -> Option<RECT> {
    let mut frame = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut frame as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        )
    }
    .ok()?;
    let (ww, wh) = (window.right - window.left, window.bottom - window.top);
    let crop = RECT {
        left: (frame.left - window.left).clamp(0, ww),
        top: (frame.top - window.top).clamp(0, wh),
        right: (frame.right - window.left).clamp(0, ww),
        bottom: (frame.bottom - window.top).clamp(0, wh),
    };
    (crop.right > crop.left && crop.bottom > crop.top).then_some(crop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_size_preserves_aspect_and_never_upscales() {
        assert_eq!(fit_size(1920, 1080, 320, 200), (320, 180));
        assert_eq!(fit_size(1000, 2000, 320, 200), (100, 200));
        assert_eq!(fit_size(100, 50, 320, 200), (100, 50));
        assert_eq!(fit_size(5000, 1, 320, 200), (320, 1));
    }

    #[test]
    fn all_black_threshold() {
        assert!(is_all_black(&[0, 0, 0, 255, 8, 8, 8, 255]));
        assert!(!is_all_black(&[0, 0, 40, 255]));
    }

    #[test]
    fn bgra_to_png_swaps_channels() {
        let png = bgra_to_png(&[255, 0, 0, 0, 0, 0, 255, 0], 2, 1).unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(
            &buf[..info.buffer_size()],
            &[0, 0, 255, 255, 255, 0, 0, 255]
        );
    }

    #[test]
    fn alpha_from_black_white_recovers_straight_alpha() {
        // Opaque red, fully transparent, half-transparent white.
        let black = [0, 0, 200, 0, 0, 0, 0, 0, 128, 128, 128, 0];
        let white = [0, 0, 200, 0, 255, 255, 255, 0, 255, 255, 255, 0];
        assert_eq!(
            alpha_from_black_white(&black, &white),
            vec![0, 0, 200, 255, 0, 0, 0, 0, 255, 255, 255, 128]
        );
    }
}
