//! Window enumeration and per-window state (`CGWindowListCopyWindowInfo`).
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSRunningApplication;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect,
};
use objc2_core_graphics::{
    kCGNullWindowID, kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowLayer, kCGWindowName,
    kCGWindowNumber, kCGWindowOwnerPID, CGRectMakeWithDictionaryRepresentation,
    CGWindowListCopyWindowInfo, CGWindowListOption,
};
use sr_core::platform::{MonitorInfo, WindowId, WindowInfo, WindowSystem};

/// [`WindowSystem`] backed by CoreGraphics window lists.
#[derive(Debug, Clone, Copy, Default)]
pub struct MacWindowSystem;

impl WindowSystem for MacWindowSystem {
    /// On-screen windows of the normal layer (0) with a title, of other
    /// processes whose executable is known (others are skipped). Titles of
    /// other apps need the Screen Recording permission.
    fn list_windows(&self) -> Vec<WindowInfo> {
        let own_pid = std::process::id() as i64;
        let options =
            CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
        descriptions(options, kCGNullWindowID)
            .iter()
            .filter_map(|d| window_info(&d, own_pid))
            .collect()
    }

    fn is_alive(&self, id: WindowId) -> bool {
        description(id).is_some()
    }

    /// Alive but not on screen: minimized, hidden, or on another Space.
    fn is_minimized(&self, id: WindowId) -> bool {
        description(id).is_some_and(|d| {
            !d.get(unsafe { kCGWindowIsOnscreen })
                .and_then(|v| v.downcast::<CFBoolean>().ok())
                .is_some_and(|b| b.as_bool())
        })
    }

    fn monitors(&self) -> Vec<MonitorInfo> {
        crate::display::monitors()
    }
}

/// The process owning window `id`, if the window exists. For tests.
#[doc(hidden)]
pub fn window_pid(id: WindowId) -> Option<i32> {
    let d = description(id)?;
    let pid = number(&d, unsafe { kCGWindowOwnerPID })?;
    i32::try_from(pid).ok()
}

/// The window's frame in global points (origin at the primary display's
/// top-left), if the window exists.
pub(crate) fn window_bounds(id: WindowId) -> Option<CGRect> {
    let d = description(id)?;
    let bounds = d
        .get(unsafe { kCGWindowBounds })?
        .downcast::<CFDictionary>()
        .ok()?;
    let mut rect = CGRect::default();
    unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut rect) }.then_some(rect)
}

type Description = CFDictionary<CFString, CFType>;

/// The description of window `id`, if it exists (on screen or not).
fn description(id: WindowId) -> Option<CFRetained<Description>> {
    let id = u32::try_from(id.0)
        .ok()
        .filter(|&id| id != kCGNullWindowID)?;
    descriptions(CGWindowListOption::OptionIncludingWindow, id)
        .iter()
        .find(|d| number(d, unsafe { kCGWindowNumber }) == Some(id.into()))
}

fn descriptions(options: CGWindowListOption, relative_to: u32) -> CFRetained<CFArray<Description>> {
    match CGWindowListCopyWindowInfo(options, relative_to) {
        // SAFETY: the window list is an array of dictionaries with string keys.
        Some(list) => unsafe { CFRetained::cast_unchecked(list) },
        None => CFArray::empty(),
    }
}

fn window_info(d: &Description, own_pid: i64) -> Option<WindowInfo> {
    if number(d, unsafe { kCGWindowLayer })? != 0 {
        return None;
    }
    let pid = number(d, unsafe { kCGWindowOwnerPID })?;
    if pid == own_pid {
        return None;
    }
    let title = d
        .get(unsafe { kCGWindowName })?
        .downcast::<CFString>()
        .ok()?
        .to_string();
    if title.is_empty() {
        return None;
    }
    let id = number(d, unsafe { kCGWindowNumber })?;
    Some(WindowInfo {
        id: WindowId(id as isize),
        exe_name: exe_name(i32::try_from(pid).ok()?)?,
        title,
    })
}

/// File name of the process's executable, e.g. `Safari`.
/// Runs in its own autorelease pool: callers include threads without a run
/// loop (the window watcher, the capture worker, blocking tasks).
fn exe_name(pid: i32) -> Option<String> {
    autoreleasepool(|_| {
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
        let name = app.executableURL()?.lastPathComponent()?.to_string();
        (!name.is_empty()).then_some(name)
    })
}

fn number(d: &Description, key: &CFString) -> Option<i64> {
    d.get(key)?.downcast::<CFNumber>().ok()?.as_i64()
}
