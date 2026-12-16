#![cfg(target_os = "macos")]
//! sr-mac: macOS implementations of the `sr-core` platform traits. The
//! public surface mirrors `sr-win`, so the app sees one shape.
//!
//! Units: monitor and work-area rectangles are pixels (points × the
//! display's scale), with the origin at the primary display's top-left.
//! Monitor `device_name`s are display UUIDs; a `WindowId` is a
//! `CGWindowID`.
mod autostart;
mod capture;
mod display;
mod encoder;
mod notify;
mod permission;
mod shell;
mod sound;
mod thumbnail;
mod watcher;
mod windows_list;

pub use autostart::launch_agent_is_stale;
pub use capture::SckCapture;
#[doc(hidden)]
pub use capture::{
    build_filter_spec, DisplayEntry, FilterSpec, PointRect, ShareableSnapshot, WindowEntry,
};
pub use display::{
    device_of_window, monitor_label, primary_work_area, scale_of_device, ui_language_is_russian,
    work_area_of_device,
};
pub use encoder::{create_encoder, create_software_encoder, VtEncoder};
pub use notify::MacNotifier;
pub use permission::{request_screen_capture, screen_capture_allowed};
pub use shell::{open_folder, open_privacy_settings, reveal_file};
pub use sound::{play, Sound};
pub use thumbnail::{monitor_thumbnail, window_thumbnail, WindowThumbnail};
pub use watcher::{watch_windows, WatchHandle};
pub use windows_list::{window_pid, MacWindowSystem};
