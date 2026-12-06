//! Finder and System Settings, through `/usr/bin/open`.
use std::io;
use std::path::Path;
use std::process::Command;

/// System Settings → Privacy & Security → Screen Recording.
const PRIVACY_SCREEN_CAPTURE: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";

/// Opens a Finder window on the folder of `p` with the file selected.
pub fn reveal_file(p: &Path) -> io::Result<()> {
    open(|c| c.arg("-R").arg(p))
}

/// Opens the folder `p` in Finder.
pub fn open_folder(p: &Path) -> io::Result<()> {
    open(|c| c.arg(p))
}

/// Opens the Screen Recording page of System Settings.
pub fn open_privacy_settings() -> io::Result<()> {
    open(|c| c.arg(PRIVACY_SCREEN_CAPTURE))
}

/// Starts `open` with the arguments `args` adds; returns once it started. A
/// background thread reaps it and logs a failure exit.
fn open(args: impl FnOnce(&mut Command) -> &mut Command) -> io::Result<()> {
    let mut cmd = Command::new("/usr/bin/open");
    args(&mut cmd);
    let mut child = cmd.spawn()?;
    std::thread::spawn(move || match child.wait() {
        Ok(s) if !s.success() => log::warn!("open failed: {s}"),
        Ok(_) => {}
        Err(e) => log::warn!("open: {e}"),
    });
    Ok(())
}
