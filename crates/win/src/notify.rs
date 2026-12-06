//! Toast notifications (`tauri-winrt-notification`).
//!
//! Clicking a "saved" toast opens Explorer with the file selected. The click
//! handler lives in this process, so it only works while the process runs
//! (the tray app does).
use sr_core::notices::Notice;
use sr_core::platform::Notifier;
use std::os::windows::process::CommandExt;
use std::path::Path;
use tauri_winrt_notification::Toast;

/// App id to use until the app is installed with its own AppUserModelID.
pub const POWERSHELL_APP_ID: &str = Toast::POWERSHELL_APP_ID;

const TITLE: &str = "Screen Replay";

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
            let path = path.to_path_buf();
            toast = toast.on_activated(move |_| {
                if let Err(e) = reveal_in_explorer(&path) {
                    log::warn!("cannot start explorer: {e}");
                }
                Ok(())
            });
        }
        if let Err(e) = toast.show() {
            log::warn!("toast failed: {e}");
        }
    }
}

/// Opens Explorer on the folder of `path` with the file selected.
pub fn reveal_in_explorer(path: &Path) -> std::io::Result<()> {
    std::process::Command::new("explorer.exe")
        .raw_arg(explorer_select_arg(path))
        .spawn()
        .map(|_| ())
}

/// Raw `explorer.exe` argument that opens the folder of `path` with the file
/// selected: `/select,"<path>"`, always quoted (Explorer splits switches on
/// commas) and with backslashes, which Explorer needs. `"` cannot occur in a
/// Windows path, so no escaping is needed.
fn explorer_select_arg(path: &Path) -> String {
    let p = path.to_string_lossy().replace('/', "\\");
    format!("/select,\"{p}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explorer_arg_quotes_path_with_spaces_and_backslashes() {
        assert_eq!(
            explorer_select_arg(Path::new("C:/Videos/Screen Record/a b.mp4")),
            "/select,\"C:\\Videos\\Screen Record\\a b.mp4\""
        );
    }

    #[test]
    fn explorer_arg_quotes_path_with_comma_and_no_spaces() {
        // Explorer splits switches on commas; an unquoted comma breaks /select.
        assert_eq!(
            explorer_select_arg(Path::new("C:\\dir\\a,b.mp4")),
            "/select,\"C:\\dir\\a,b.mp4\""
        );
    }

    /// Shows a real toast; run by hand (`cargo test -p sr-win -- --ignored toast`).
    #[test]
    #[ignore]
    fn toast_shows_without_panicking() {
        ToastNotifier::new(POWERSHELL_APP_ID)
            .notify(&Notice::Saved("C:/Windows/notepad.exe".into()));
    }
}
