#![cfg(windows)]
//! sr-win: Windows-specific implementations of the `sr-core` platform traits.
//!
//! DPI: this crate never changes the process DPI awareness. Monitor sizes are
//! physical pixels only when the process is Per-Monitor-V2 aware (the app sets
//! that in its manifest).
mod capture;
mod display;
mod encoder;
mod monitors;
mod notify;
mod sound;
mod thumbnail;
mod win_events;
mod windows_list;

pub use capture::WgcCapture;
pub use display::{
    device_of_window, exclude_from_capture, primary_work_area, scale_of_device,
    ui_language_is_russian, work_area_of_device,
};
pub use encoder::{create_encoder, create_software_encoder, MfEncoder};
pub use notify::{reveal_in_explorer, ToastNotifier, POWERSHELL_APP_ID};
pub use sound::{play, Sound};
pub use thumbnail::{monitor_thumbnail, window_thumbnail, WindowThumbnail};
pub use win_events::{watch_windows, WatchHandle};
pub use windows_list::WinWindowSystem;
