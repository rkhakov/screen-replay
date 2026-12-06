//! Toast notifications (`tauri-winrt-notification`).
//!
//! Clicking a "saved" toast opens Explorer with the file selected. The click
//! handler lives in this process, so it only works while the process runs
//! (the tray app does).
use sr_core::notices::Notice;
use sr_core::platform::Notifier;
use std::ffi::OsString;
use std::path::Path;
use tauri_winrt_notification::Toast;

/// App id to use until the app is installed with its own AppUserModelID.
pub const POWERSHELL_APP_ID: &str = Toast::POWERSHELL_APP_ID;

const TITLE: &str = "Screen Record";

/// [`Notifier`] showing Windows toasts. Failures are logged, never fatal.
#[derive(Debug, Clone)]
pub struct ToastNotifier {
    app_id: String,
}

impl ToastNotifier {
    /// `app_id`: the AppUserModelID the toasts are shown under.
    pub fn new(app_id: &str) -> Self {
        Self {
            app_id: app_id.to_string(),
        }
    }
}

impl Notifier for ToastNotifier {
    fn notify(&self, n: &Notice) {
        let mut toast = Toast::new(&self.app_id).title(TITLE).text1(&n.text());
        if let Some(path) = n.opens_file() {
            let args = explorer_select_args(path);
            toast = toast.on_activated(move |_| {
                if let Err(e) = std::process::Command::new("explorer.exe")
                    .args(&args)
                    .spawn()
                {
                    eprintln!("sr-win: cannot start explorer: {e}");
                }
                Ok(())
            });
        }
        if let Err(e) = toast.show() {
            eprintln!("sr-win: toast failed: {e}");
        }
    }
}

/// Arguments for `explorer.exe` that open the folder of `path` with the file
/// selected: `/select,` and the path (with backslashes, which Explorer needs).
fn explorer_select_args(path: &Path) -> [OsString; 2] {
    let p = path.to_string_lossy().replace('/', "\\");
    ["/select,".into(), p.into()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_args_select_file_with_backslashes() {
        let args = explorer_select_args(Path::new("C:/Videos/Screen Record/a b.mp4"));
        assert_eq!(args[0], "/select,");
        assert_eq!(args[1], "C:\\Videos\\Screen Record\\a b.mp4");
    }

    /// Shows a real toast; run by hand (`cargo test -p sr-win -- --ignored toast`).
    #[test]
    #[ignore]
    fn toast_shows_without_panicking() {
        ToastNotifier::new(POWERSHELL_APP_ID)
            .notify(&Notice::Saved("C:/Windows/notepad.exe".into()));
    }
}
