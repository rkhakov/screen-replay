//! Everything the app needs from the OS, under the same names on every
//! platform. Apart from the macOS startup line in `main.rs`, this is the only
//! module of the app with OS `#[cfg]`s: Windows uses `sr-win` and Win32, macOS
//! uses `sr-mac` and AppKit.
pub use imp::*;

#[cfg(windows)]
mod imp {
    use sr_core::{CaptureSource, MonitorInfo};
    use std::io;
    use std::path::{Path, PathBuf};
    use tauri::{PhysicalPosition, PhysicalSize, WebviewWindow};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SW_HIDE,
    };

    pub use sr_win::{
        create_encoder, device_of_window, monitor_thumbnail, play, primary_work_area,
        scale_of_device, window_thumbnail, work_area_of_device, Sound, WatchHandle,
    };

    pub type WindowSystemImpl = sr_win::WinWindowSystem;
    pub type PlatformNotifier = sr_win::ToastNotifier;

    /// Release builds use the bundle identifier, which the NSIS installer sets as
    /// the AppUserModelID of the Start-menu shortcut. Debug builds are not
    /// installed, so they borrow PowerShell's AppUserModelID.
    #[cfg(not(debug_assertions))]
    pub const TOAST_APP_ID: &str = "com.rkhakov.screen-replay";
    #[cfg(debug_assertions)]
    pub const TOAST_APP_ID: &str = sr_win::POWERSHELL_APP_ID;

    pub fn new_capture(fps: u32) -> Box<dyn CaptureSource> {
        Box::new(sr_win::WgcCapture::new(fps))
    }

    pub fn watch_windows(f: impl Fn() + Send + 'static) -> anyhow::Result<WatchHandle> {
        Ok(sr_win::watch_windows(f)?)
    }

    pub fn new_notifier() -> PlatformNotifier {
        sr_win::ToastNotifier::new(TOAST_APP_ID)
    }

    /// Opens Explorer on the folder of `p` with the file selected.
    pub fn reveal_file(p: &Path) -> io::Result<()> {
        sr_win::reveal_in_explorer(p)
    }

    /// Opens the folder `p` in Explorer; the path is passed as it is.
    pub fn open_folder(p: &Path) -> io::Result<()> {
        std::process::Command::new("explorer.exe")
            .arg(p)
            .spawn()
            .map(|_| ())
    }

    /// `p` with the separators Explorer needs: it understands only
    /// backslashes.
    pub fn explorer_path(p: &Path) -> PathBuf {
        PathBuf::from(p.display().to_string().replace('/', "\\"))
    }

    /// The GDI device name without its `\\.\` prefix, e.g. `DISPLAY1`.
    pub fn monitor_label(m: &MonitorInfo) -> String {
        let name = &m.device_name;
        name.strip_prefix(r"\\.\").unwrap_or(name).to_string()
    }

    /// Whether the Windows UI language is Russian.
    pub fn system_language_is_russian() -> bool {
        sr_win::ui_language_is_russian()
    }

    /// The uninstaller removes the entry, so it never outlives a renamed exe.
    pub fn autostart_is_stale(_app_name: &str) -> bool {
        false
    }

    /// Windows needs no permission to record the screen.
    pub fn screen_capture_allowed() -> bool {
        true
    }

    pub fn request_screen_capture() {}

    pub fn open_privacy_settings() -> io::Result<()> {
        Ok(())
    }

    /// Hides the pill from screen capture (`WDA_EXCLUDEFROMCAPTURE`).
    /// `Some(success)`, or `None` (already logged) without a native window.
    pub fn pill_exclude_from_capture(w: &WebviewWindow) -> Option<bool> {
        match w.hwnd() {
            Ok(h) => Some(sr_win::exclude_from_capture(h.0 as isize)),
            Err(e) => {
                log::warn!("indicator: no HWND, no pill: {e}");
                None
            }
        }
    }

    /// Moves the window's top-left corner to `(x, y)`: physical pixels of
    /// the virtual screen. `scale` (the target display's) is not needed here.
    pub fn move_window(w: &WebviewWindow, x: i32, y: i32, _scale: f64) {
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }

    /// Sizes the window to `width`×`height` physical pixels.
    pub fn resize_window(w: &WebviewWindow, width: u32, height: u32, _scale: f64) {
        let _ = w.set_size(PhysicalSize::new(width, height));
    }

    /// Shows the window on top without activating it. Tauri's `show()` uses
    /// `SW_SHOW`, which would take the focus from the user's window, so the pill
    /// is shown and hidden with Win32 calls only.
    pub fn pill_show_inactive(w: &WebviewWindow) {
        let Some(hwnd) = hwnd_of(w) else {
            return;
        };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        if let Err(e) = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) } {
            log::warn!("indicator show: {e}");
        }
    }

    pub fn pill_hide(w: &WebviewWindow) {
        if let Some(hwnd) = hwnd_of(w) {
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    fn hwnd_of(w: &WebviewWindow) -> Option<HWND> {
        w.hwnd().ok().map(|h| HWND(h.0))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior, NSWindowSharingType,
    };
    use sr_core::i18n::tr;
    use sr_core::{CaptureSource, MonitorInfo};
    use std::path::{Path, PathBuf};
    use tauri::{LogicalPosition, LogicalSize, WebviewWindow};

    pub use sr_mac::{
        create_encoder, device_of_window, monitor_thumbnail, open_folder, play, primary_work_area,
        reveal_file, scale_of_device, watch_windows, window_thumbnail, work_area_of_device, Sound,
        WatchHandle,
    };
    pub use sr_mac::{open_privacy_settings, request_screen_capture, screen_capture_allowed};

    pub type WindowSystemImpl = sr_mac::MacWindowSystem;
    pub type PlatformNotifier = sr_mac::MacNotifier;

    pub fn new_capture(fps: u32) -> Box<dyn CaptureSource> {
        Box::new(sr_mac::SckCapture::new(fps))
    }

    pub fn new_notifier() -> PlatformNotifier {
        sr_mac::MacNotifier::new()
    }

    /// Paths need no conversion for Finder.
    pub fn explorer_path(p: &Path) -> PathBuf {
        p.to_path_buf()
    }

    /// The display's name, e.g. "Built-in Retina Display".
    pub fn monitor_label(m: &MonitorInfo) -> String {
        sr_mac::monitor_label(&m.device_name).unwrap_or_else(|| tr("ui.monitor_display"))
    }

    /// Whether the user's preferred language is Russian.
    pub fn system_language_is_russian() -> bool {
        sr_mac::ui_language_is_russian()
    }

    /// Whether the autostart entry starts another program than this one.
    /// Never in debug builds: they must not take over the installed app's entry.
    pub fn autostart_is_stale(app_name: &str) -> bool {
        if cfg!(debug_assertions) {
            return false;
        }
        let exe = std::env::current_exe().and_then(|p| p.canonicalize());
        let (Some(home), Ok(exe)) = (dirs::home_dir(), exe) else {
            return false;
        };
        let plist = home.join(format!("Library/LaunchAgents/{app_name}.plist"));
        sr_mac::launch_agent_is_stale(&plist, &exe)
    }

    /// Keeps the pill out of other apps' screen recordings
    /// (`NSWindowSharingNone`). `None` (already logged) off the main thread or
    /// without a native window. Main thread.
    pub fn pill_exclude_from_capture(w: &WebviewWindow) -> Option<bool> {
        with_ns_window(w, |win| win.setSharingType(NSWindowSharingType::None)).map(|_| true)
    }

    /// Moves the window's top-left corner to `(x, y)`, given in the pixels
    /// `sr-mac` reports: points times the target display's `scale`. AppKit
    /// places windows in points, and tao would divide physical pixels by the
    /// scale of the display the window is on *now*, which puts it off-screen
    /// when the displays' scales differ, so the position goes in as points.
    pub fn move_window(w: &WebviewWindow, x: i32, y: i32, scale: f64) {
        let s = scale.max(f64::EPSILON);
        let _ = w.set_position(LogicalPosition::new(f64::from(x) / s, f64::from(y) / s));
    }

    /// Sizes the window to `width`×`height` pixels of a display with `scale`,
    /// passed as points for the same reason as in [`move_window`].
    pub fn resize_window(w: &WebviewWindow, width: u32, height: u32, scale: f64) {
        let s = scale.max(f64::EPSILON);
        let _ = w.set_size(LogicalSize::new(
            f64::from(width) / s,
            f64::from(height) / s,
        ));
    }

    /// Shows the pill above other windows, on every Space and next to
    /// full-screen apps, without activating the app. Main thread.
    pub fn pill_show_inactive(w: &WebviewWindow) {
        with_ns_window(w, |win| {
            win.setLevel(NSStatusWindowLevel);
            win.setCollectionBehavior(
                win.collectionBehavior()
                    | NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::Stationary,
            );
            win.orderFrontRegardless();
        });
    }

    /// Main thread.
    pub fn pill_hide(w: &WebviewWindow) {
        with_ns_window(w, |win| win.orderOut(None));
    }

    /// Runs `f` on the window's `NSWindow`; `None` (logged) off the main
    /// thread or without a native window.
    fn with_ns_window<R>(w: &WebviewWindow, f: impl FnOnce(&NSWindow) -> R) -> Option<R> {
        if MainThreadMarker::new().is_none() {
            log::warn!("indicator: NSWindow used off the main thread, ignored");
            return None;
        }
        match w.ns_window() {
            // SAFETY: Tauri returns the live `NSWindow` of this window, and
            // we are on the main thread.
            Ok(ptr) if !ptr.is_null() => Some(f(unsafe { &*ptr.cast::<NSWindow>() })),
            Ok(_) => {
                log::warn!("indicator: no NSWindow");
                None
            }
            Err(e) => {
                log::warn!("indicator: no NSWindow: {e}");
                None
            }
        }
    }
}
