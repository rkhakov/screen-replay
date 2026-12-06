//! The Screen Recording permission (TCC).
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};

/// Whether this process may record the screen. Never prompts.
pub fn screen_capture_allowed() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Asks for the permission: shows the system prompt the first time; later
/// calls do nothing visible. A grant applies after the app restarts.
pub fn request_screen_capture() {
    let _ = CGRequestScreenCaptureAccess();
}
