//! Monitors, per-display geometry and scale, and the system language.
//!
//! Rectangles are pixels: global points (origin at the primary display's
//! top-left, y down) times the display's scale.
use crate::windows_list::window_bounds;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_core_foundation::{CFRetained, CGPoint, CFUUID};
use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGError,
    CGGetActiveDisplayList, CGGetDisplaysWithPoint, CGGetDisplaysWithRect, CGMainDisplayID,
};
use objc2_foundation::{ns_string, NSArray, NSLocale, NSNumber};
use sr_core::platform::{MonitorInfo, WindowId};
use sr_core::Rect;
use std::ptr::NonNull;

#[link(name = "ColorSync", kind = "framework")]
extern "C" {
    /// Declared in ColorSync; not in `objc2-core-graphics`. Returns +1.
    fn CGDisplayCreateUUIDFromDisplayID(display: CGDirectDisplayID) -> Option<NonNull<CFUUID>>;
}

/// The active displays, in pixels, named by their UUIDs.
pub(crate) fn monitors() -> Vec<MonitorInfo> {
    active_displays()
        .into_iter()
        .filter_map(|d| {
            let (width, height) = pixel_size(d)?;
            let b = CGDisplayBounds(d);
            let scale = scale_of(d);
            Some(MonitorInfo {
                device_name: uuid_of(d)?,
                width,
                height,
                x: (b.origin.x * scale).round() as i32,
                y: (b.origin.y * scale).round() as i32,
            })
        })
        .collect()
}

/// The UUID of the display containing the centre of window `id` (else of a
/// display the window overlaps). `None` if the window does not exist or is
/// on no display.
pub fn device_of_window(id: WindowId) -> Option<String> {
    let r = window_bounds(id)?;
    let centre = CGPoint::new(
        r.origin.x + r.size.width / 2.0,
        r.origin.y + r.size.height / 2.0,
    );
    let (mut d, mut n) = (0, 0);
    let mut found = unsafe { CGGetDisplaysWithPoint(centre, 1, &mut d, &mut n) };
    if found != CGError::Success || n == 0 {
        found = unsafe { CGGetDisplaysWithRect(r, 1, &mut d, &mut n) };
    }
    (found == CGError::Success && n > 0)
        .then(|| uuid_of(d))
        .flatten()
}

/// The work area (the display minus the menu bar and the Dock) of display
/// `uuid`, in pixels.
pub fn work_area_of_device(uuid: &str) -> Option<Rect> {
    work_area(display_of(uuid)?)
}

/// The work area of the main display. Falls back to the main display's
/// bounds if it cannot be queried.
pub fn primary_work_area() -> Rect {
    let d = CGMainDisplayID();
    work_area(d).unwrap_or_else(|| {
        let s = scale_of(d);
        let b = CGDisplayBounds(d);
        Rect {
            x: (b.origin.x * s).round() as i32,
            y: (b.origin.y * s).round() as i32,
            w: (b.size.width * s).round() as u32,
            h: (b.size.height * s).round() as u32,
        }
    })
}

/// Pixels per point of display `uuid`, 1.0 if it is unknown.
pub fn scale_of_device(uuid: &str) -> f64 {
    display_of(uuid).map_or(1.0, scale_of)
}

/// The display's name as System Settings shows it, e.g. "Built-in Retina
/// Display".
pub fn monitor_label(uuid: &str) -> Option<String> {
    let d = display_of(uuid)?;
    let screens = screens();
    let screen = screens.iter().find(|s| screen_number(s) == Some(d))?;
    let name = screen.localizedName().to_string();
    (!name.is_empty()).then_some(name)
}

/// Whether the user's preferred language is Russian.
pub fn ui_language_is_russian() -> bool {
    NSLocale::preferredLanguages()
        .firstObject()
        .is_some_and(|l| l.to_string().starts_with("ru"))
}

fn active_displays() -> Vec<CGDirectDisplayID> {
    let mut n = 0u32;
    if unsafe { CGGetActiveDisplayList(0, std::ptr::null_mut(), &mut n) } != CGError::Success {
        return Vec::new();
    }
    let mut ids = vec![0; n as usize];
    if unsafe { CGGetActiveDisplayList(n, ids.as_mut_ptr(), &mut n) } != CGError::Success {
        return Vec::new();
    }
    ids.truncate(n as usize);
    ids
}

fn uuid_of(d: CGDirectDisplayID) -> Option<String> {
    let uuid = unsafe { CGDisplayCreateUUIDFromDisplayID(d) }?;
    // SAFETY: a "Create" function returns a retained object.
    let uuid = unsafe { CFRetained::from_raw(uuid) };
    Some(CFUUID::new_string(None, Some(&uuid))?.to_string())
}

/// The active display with UUID `uuid` (compared without case).
fn display_of(uuid: &str) -> Option<CGDirectDisplayID> {
    active_displays()
        .into_iter()
        .find(|&d| uuid_of(d).is_some_and(|u| u.eq_ignore_ascii_case(uuid)))
}

/// The display's current mode in pixels (a Retina mode's backing size).
fn pixel_size(d: CGDirectDisplayID) -> Option<(u32, u32)> {
    let mode = CGDisplayCopyDisplayMode(d)?;
    let w = CGDisplayMode::pixel_width(Some(&mode));
    let h = CGDisplayMode::pixel_height(Some(&mode));
    Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?)).filter(|&(w, h)| w > 0 && h > 0)
}

/// Pixels per point: the mode's pixel width over the bounds' point width.
fn scale_of(d: CGDirectDisplayID) -> f64 {
    let points = CGDisplayBounds(d).size.width;
    match pixel_size(d) {
        Some((w, _)) if points > 0.0 => w as f64 / points,
        _ => 1.0,
    }
}

fn work_area(d: CGDirectDisplayID) -> Option<Rect> {
    let screens = screens();
    // The first screen is the primary one (with the menu bar); AppKit's
    // y axis starts at its bottom edge.
    let primary_height = screens.firstObject()?.frame().size.height;
    let screen = screens.iter().find(|s| screen_number(s) == Some(d))?;
    let vf = screen.visibleFrame();
    let s = screen.backingScaleFactor();
    let top = primary_height - (vf.origin.y + vf.size.height);
    Some(Rect {
        x: (vf.origin.x * s).round() as i32,
        y: (top * s).round() as i32,
        w: (vf.size.width * s).round() as u32,
        h: (vf.size.height * s).round() as u32,
    })
}

/// The CoreGraphics display of an `NSScreen`.
fn screen_number(s: &NSScreen) -> Option<CGDirectDisplayID> {
    let n = s
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))?;
    Some(n.downcast::<NSNumber>().ok()?.unsignedIntValue())
}

/// `NSScreen.screens`. AppKit marks `NSScreen` main-thread-only; off the
/// main thread (the engine, tests) only read-only geometry and names are
/// queried, which AppKit serves from any thread.
fn screens() -> Retained<NSArray<NSScreen>> {
    // SAFETY: see above; nothing is mutated and no screen is retained
    // beyond the caller.
    let mtm =
        MainThreadMarker::new().unwrap_or_else(|| unsafe { MainThreadMarker::new_unchecked() });
    NSScreen::screens(mtm)
}
