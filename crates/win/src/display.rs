//! Per-monitor geometry and DPI, capture exclusion for overlay windows, and
//! the Windows UI language.
//! Coordinates are virtual-screen physical pixels when the process is
//! Per-Monitor-V2 DPI aware.
use crate::monitors::{device_name_of, handle_of_device, monitor_info_ex};
use sr_core::platform::WindowId;
use sr_core::Rect;
use std::ffi::c_void;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Gdi::{
    MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, IsWindow, SetWindowDisplayAffinity, SM_CXSCREEN, SM_CYSCREEN,
    WDA_EXCLUDEFROMCAPTURE,
};

/// Whether the user's Windows UI language is Russian.
pub fn ui_language_is_russian() -> bool {
    is_russian_langid(unsafe { GetUserDefaultUILanguage() })
}

/// LANG_RUSSIAN, the primary language of a LANGID (its low 10 bits).
fn is_russian_langid(langid: u16) -> bool {
    langid & 0x3FF == 0x19
}

/// The work area (`rcWork`: the monitor minus taskbar and docked bars) of the
/// monitor with GDI device name `device_name`, e.g. `\\.\DISPLAY1`.
pub fn work_area_of_device(device_name: &str) -> Option<Rect> {
    work_area(handle_of_device(device_name)?)
}

/// The work area of the primary monitor. Falls back to the primary screen
/// size at the origin if the monitor cannot be queried.
pub fn primary_work_area() -> Rect {
    let m = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    work_area(m).unwrap_or_else(|| unsafe {
        Rect {
            x: 0,
            y: 0,
            w: GetSystemMetrics(SM_CXSCREEN).max(0) as u32,
            h: GetSystemMetrics(SM_CYSCREEN).max(0) as u32,
        }
    })
}

/// The GDI device name of the monitor the window is on (or nearest to).
/// `None` if the window does not exist.
pub fn device_of_window(id: WindowId) -> Option<String> {
    let hwnd = HWND(id.0 as *mut c_void);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return None;
    }
    let m = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    monitor_info_ex(m).map(|info| device_name_of(&info))
}

/// The effective scale (DPI / 96) of the monitor, 1.0 if it is unknown.
pub fn scale_of_device(device_name: &str) -> f64 {
    let Some(m) = handle_of_device(device_name) else {
        return 1.0;
    };
    let (mut x, mut y) = (0u32, 0u32);
    match unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y) } {
        Ok(()) if x > 0 => x as f64 / 96.0,
        _ => 1.0,
    }
}

/// Hides a window of this process from screen capture
/// (`WDA_EXCLUDEFROMCAPTURE`). True on success. Fails for windows of other
/// processes and on Windows builds before 10 2004.
pub fn exclude_from_capture(hwnd: isize) -> bool {
    let hwnd = HWND(hwnd as *mut c_void);
    unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }.is_ok()
}

fn work_area(m: HMONITOR) -> Option<Rect> {
    if m.is_invalid() {
        return None;
    }
    let RECT {
        left,
        top,
        right,
        bottom,
    } = monitor_info_ex(m)?.monitorInfo.rcWork;
    Some(Rect {
        x: left,
        y: top,
        w: (right - left).max(0) as u32,
        h: (bottom - top).max(0) as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_is_detected_by_primary_language() {
        assert!(is_russian_langid(0x0419)); // ru-RU
        assert!(is_russian_langid(0x0819)); // ru-MD
        assert!(!is_russian_langid(0x0409)); // en-US
        assert!(!is_russian_langid(0x0422)); // uk-UA
    }
}
