//! sr-win: Windows-specific implementations of the `sr-core` platform traits.
//!
//! DPI: this crate never changes the process DPI awareness. Monitor sizes are
//! physical pixels only when the process is Per-Monitor-V2 aware (the app sets
//! that in its manifest).
mod capture;
mod monitors;
mod win_events;
mod windows_list;

pub use capture::WgcCapture;
pub use win_events::{watch_windows, WatchHandle};
pub use windows_list::WinWindowSystem;
