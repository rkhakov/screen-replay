//! Everything the app needs from the OS, under the same names on every
//! platform. This is the only module of the app with OS `#[cfg]`s: Windows
//! uses `sr-win` and Win32, macOS uses `sr-mac` and AppKit.
pub use imp::*;

#[cfg(windows)]
mod imp {
    use sr_core::{CaptureSource, MonitorInfo};
    use std::ffi::c_void;
    use std::io;
    use std::path::{Path, PathBuf};
    use tauri::WebviewWindow;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_SHOWWINDOW, SW_HIDE,
    };

    pub use sr_win::{
        create_encoder, device_of_window, play, primary_work_area, scale_of_device,
        window_thumbnail, work_area_of_device, Sound, WatchHandle,
    };

    pub type WindowSystemImpl = sr_win::WinWindowSystem;
    pub type PlatformNotifier = sr_win::ToastNotifier;

    /// Release builds use the bundle identifier, which the NSIS installer sets as
    /// the AppUserModelID of the Start-menu shortcut. Debug builds are not
    /// installed, so they borrow PowerShell's AppUserModelID.
    #[cfg(not(debug_assertions))]
    pub const TOAST_APP_ID: &str = "com.screenrecord.app";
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

    /// Windows needs no permission to record the screen.
    #[allow(dead_code)] // used by the permission banner (macOS support, Task 8)
    pub fn screen_capture_allowed() -> bool {
        true
    }

    #[allow(dead_code)] // used at setup (macOS support, Task 8)
    pub fn request_screen_capture() {}

    #[allow(dead_code)] // used by the permission banner (macOS support, Task 8)
    pub fn open_privacy_settings() -> io::Result<()> {
        Ok(())
    }

    /// Hides the pill from screen capture (`WDA_EXCLUDEFROMCAPTURE`). True on
    /// success.
    pub fn pill_exclude_from_capture(w: &WebviewWindow) -> bool {
        match w.hwnd() {
            Ok(h) => sr_win::exclude_from_capture(h.0 as isize),
            Err(e) => {
                log::warn!("indicator: no HWND, no pill: {e}");
                false
            }
        }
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
        w.hwnd().ok().map(|h| HWND(h.0 as *mut c_void))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use anyhow::anyhow;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior, NSWindowSharingType,
    };
    use sr_core::i18n::tr;
    use sr_core::{
        CaptureEvent, CaptureSource, CaptureTarget, EncoderParams, MonitorInfo, Notice, Notifier,
        VideoEncoder, WindowId,
    };
    use std::path::{Path, PathBuf};
    use tauri::WebviewWindow;

    pub use sr_mac::{
        device_of_window, open_folder, play, primary_work_area, reveal_file, scale_of_device,
        work_area_of_device, Sound,
    };
    #[allow(unused_imports)] // used by the permission flow (macOS support, Task 8)
    pub use sr_mac::{open_privacy_settings, request_screen_capture, screen_capture_allowed};

    pub type WindowSystemImpl = sr_mac::MacWindowSystem;
    pub type PlatformNotifier = LogNotifier;

    /// Until ScreenCaptureKit capture lands: every start fails.
    struct PendingCapture;

    impl CaptureSource for PendingCapture {
        fn start(
            &mut self,
            _target: &CaptureTarget,
            _cursor: bool,
            _sink: Box<dyn FnMut(CaptureEvent) + Send>,
        ) -> anyhow::Result<()> {
            Err(anyhow!("capture not implemented yet"))
        }

        fn stop(&mut self) {}
    }

    pub fn new_capture(_fps: u32) -> Box<dyn CaptureSource> {
        Box::new(PendingCapture)
    }

    /// Until the VideoToolbox encoder lands: always fails.
    pub fn create_encoder(_p: &EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>> {
        Err(anyhow!("encoder not implemented yet"))
    }

    /// No window watcher yet, so no handle can exist.
    pub enum WatchHandle {}

    /// Dropping a handle stops its watcher, as on Windows.
    impl Drop for WatchHandle {
        fn drop(&mut self) {
            match *self {}
        }
    }

    pub fn watch_windows(_f: impl Fn() + Send + 'static) -> anyhow::Result<WatchHandle> {
        Err(anyhow!("not implemented yet"))
    }

    /// Until notifications land: notices only go to the log.
    pub struct LogNotifier;

    impl Notifier for LogNotifier {
        fn notify(&self, n: &Notice) {
            log::info!("notice: {}", n.text());
        }
    }

    pub fn new_notifier() -> PlatformNotifier {
        LogNotifier
    }

    /// Paths need no conversion for Finder.
    pub fn explorer_path(p: &Path) -> PathBuf {
        p.to_path_buf()
    }

    /// Same shape as `sr_win::WindowThumbnail`; no snapshots on macOS yet.
    #[allow(dead_code)] // built once window thumbnails land
    pub struct WindowThumbnail {
        pub image_png: Option<Vec<u8>>,
        pub icon_png: Option<Vec<u8>>,
        pub minimized: bool,
    }

    pub fn window_thumbnail(_id: WindowId) -> Option<WindowThumbnail> {
        None
    }

    /// The display's name, e.g. "Built-in Retina Display".
    pub fn monitor_label(m: &MonitorInfo) -> String {
        sr_mac::monitor_label(&m.device_name).unwrap_or_else(|| tr("ui.monitor_display"))
    }

    /// Whether the user's preferred language is Russian.
    pub fn system_language_is_russian() -> bool {
        sr_mac::ui_language_is_russian()
    }

    /// Keeps the pill out of other apps' screen recordings
    /// (`NSWindowSharingNone`). Main thread.
    pub fn pill_exclude_from_capture(w: &WebviewWindow) -> bool {
        with_ns_window(w, |win| win.setSharingType(NSWindowSharingType::None)).is_some()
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
