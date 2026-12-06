use crate::i18n::{tr, tr_args};
use std::path::{Path, PathBuf};

/// User-facing notifications. All texts live here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    PresetNotFound(String),
    PresetFound(String),
    PresetSwitched(String),
    SwitchBlocked,
    Minimized,
    WindowClosed(String),
    ResizeRestart,
    Saved(PathBuf),
    /// The encoder failed mid-recording; the file holds everything up to the failure.
    RecordingInterrupted(PathBuf),
    /// Saving failed; the detail (usually an OS error) follows the text.
    SaveFailed(String),
    /// Start/Stop without a single captured frame.
    NoFrames,
    /// The encoder could not be created or failed before the file was opened.
    EncoderFailed,
    /// No encoder could be created: nothing is buffered until a retry succeeds.
    EncoderUnavailable,
    MonitorChanged(String),
    /// The monitor of a Monitor/Region preset went away while bound.
    MonitorUnavailable(String),
    NoPresets,
    /// The OS denied screen recording access; capture cannot start.
    CapturePermissionNeeded,
    /// Hotkeys that could not be registered, joined with ", ".
    HotkeyBusy(String),
    RecordingStarted,
    /// Stopped; the post-roll still has this many seconds to go.
    Finishing(u32),
}

impl Notice {
    /// The text in the current language (see [`crate::i18n`]).
    pub fn text(&self) -> String {
        let name = |key, n: &str| tr_args(key, &[("name", n)]);
        let file = |key, p: &Path| tr_args(key, &[("file", &file_label(p))]);
        match self {
            Notice::PresetNotFound(n) => name("notice.preset_not_found", n),
            Notice::PresetFound(n) => name("notice.preset_found", n),
            Notice::PresetSwitched(n) => name("notice.preset_switched", n),
            Notice::SwitchBlocked => tr("notice.switch_blocked"),
            Notice::Minimized => tr("notice.minimized"),
            Notice::WindowClosed(n) => name("notice.window_closed", n),
            Notice::ResizeRestart => tr("notice.resize_restart"),
            Notice::Saved(p) => file("notice.saved", p),
            Notice::RecordingInterrupted(p) => file("notice.recording_interrupted", p),
            Notice::SaveFailed(e) => tr_args("notice.save_failed", &[("error", e)]),
            Notice::NoFrames => tr("notice.no_frames"),
            Notice::EncoderFailed => tr("notice.encoder_failed"),
            Notice::EncoderUnavailable => tr("notice.encoder_unavailable"),
            Notice::MonitorChanged(n) => name("notice.monitor_changed", n),
            Notice::MonitorUnavailable(n) => name("notice.monitor_unavailable", n),
            Notice::NoPresets => tr("notice.no_presets"),
            Notice::CapturePermissionNeeded => tr("notice.capture_permission_needed"),
            Notice::HotkeyBusy(keys) => tr_args("notice.hotkey_busy", &[("keys", keys)]),
            Notice::RecordingStarted => tr("notice.recording_started"),
            Notice::Finishing(n) => tr_args("notice.finishing", &[("secs", &n.to_string())]),
        }
    }

    /// Errors are always shown, whatever the notification toggles say.
    pub fn is_error(&self) -> bool {
        matches!(
            self,
            Notice::SaveFailed(_)
                | Notice::RecordingInterrupted(_)
                | Notice::NoFrames
                | Notice::EncoderFailed
                | Notice::CapturePermissionNeeded
        )
    }

    /// Path to open when the user clicks the notification.
    pub fn opens_file(&self) -> Option<&Path> {
        match self {
            Notice::Saved(p) | Notice::RecordingInterrupted(p) => Some(p.as_path()),
            _ => None,
        }
    }
}

/// File name of `p`, or the whole path if it has none.
fn file_label(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{set_lang, Lang, TEST_LANG_LOCK};

    /// Texts in the current language: English by default, Russian verbatim.
    #[test]
    fn notice_texts() {
        /// Restores English even if an assert fails, so no other test
        /// sees the global language left as Russian.
        struct RestoreEnglish;
        impl Drop for RestoreEnglish {
            fn drop(&mut self) {
                set_lang(Lang::En);
            }
        }
        let _guard = TEST_LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _restore = RestoreEnglish;
        set_lang(Lang::En);
        assert_eq!(
            Notice::Saved("C:/v/a.mp4".into()).text(),
            "Recording saved: a.mp4"
        );
        assert_eq!(
            Notice::PresetNotFound("Browser".into()).text(),
            "Preset “Browser” can't find its window — set it up again"
        );
        assert_eq!(Notice::Finishing(5).text(), "Stopped — recording 5 s more");
        assert_eq!(
            Notice::SaveFailed("disk full".into()).text(),
            "Couldn't save the recording: disk full"
        );

        set_lang(Lang::Ru);
        assert_eq!(
            Notice::Minimized.text(),
            "Окно свёрнуто — на записи его не видно"
        );
        assert_eq!(
            Notice::Saved("C:/v/a.mp4".into()).text(),
            "Запись сохранена: a.mp4"
        );
        assert_eq!(
            Notice::PresetNotFound("Браузер".into()).text(),
            "Пресет «Браузер» не нашёл окно — настройте заново"
        );
        assert_eq!(
            Notice::PresetFound("X".into()).text(),
            "Пресет «X» нашёл окно"
        );
        assert_eq!(
            Notice::PresetSwitched("X".into()).text(),
            "Активный пресет: X"
        );
        assert_eq!(
            Notice::SwitchBlocked.text(),
            "Идёт запись — пресет можно сменить после сохранения"
        );
        assert_eq!(
            Notice::WindowClosed("X".into()).text(),
            "Окно пресета «X» закрыто"
        );
        assert_eq!(
            Notice::ResizeRestart.text(),
            "Размер окна изменился — запас «до» набирается заново"
        );
        assert_eq!(
            Notice::SaveFailed("диск полон".into()).text(),
            "Не удалось сохранить запись: диск полон"
        );
        assert_eq!(
            Notice::MonitorChanged("X".into()).text(),
            "Монитор пресета «X» изменился — настройте заново"
        );
        assert_eq!(
            Notice::MonitorUnavailable("X".into()).text(),
            "Монитор пресета «X» недоступен"
        );
        assert_eq!(
            Notice::NoPresets.text(),
            "Нет активного пресета — создайте его в настройках"
        );
        assert_eq!(
            Notice::RecordingInterrupted("C:/v/a.mp4".into()).text(),
            "Запись прервана из-за ошибки кодировщика, сохранено до момента сбоя: a.mp4"
        );
        assert_eq!(
            Notice::NoFrames.text(),
            "Не удалось сохранить запись: нет кадров для записи"
        );
        assert_eq!(
            Notice::EncoderFailed.text(),
            "Не удалось сохранить запись: ошибка кодировщика видео"
        );
        assert_eq!(
            Notice::EncoderUnavailable.text(),
            "Не удалось запустить кодировщик видео — запись недоступна, повторяю попытки"
        );
        assert_eq!(
            Notice::HotkeyBusy("Ctrl+Shift+F9, Ctrl+Shift+F11".into()).text(),
            "Хоткей занят: Ctrl+Shift+F9, Ctrl+Shift+F11"
        );
        assert_eq!(Notice::RecordingStarted.text(), "Запись началась");
        assert_eq!(
            Notice::Finishing(5).text(),
            "Остановлено — дописываю ещё 5 с"
        );
    }

    #[test]
    fn is_error_classification() {
        let p = || PathBuf::from("C:/v/a.mp4");
        let errors = [
            Notice::SaveFailed("x".into()),
            Notice::RecordingInterrupted(p()),
            Notice::NoFrames,
            Notice::EncoderFailed,
            Notice::CapturePermissionNeeded,
        ];
        let others = [
            Notice::PresetNotFound("x".into()),
            Notice::PresetFound("x".into()),
            Notice::PresetSwitched("x".into()),
            Notice::SwitchBlocked,
            Notice::Minimized,
            Notice::WindowClosed("x".into()),
            Notice::ResizeRestart,
            Notice::Saved(p()),
            Notice::EncoderUnavailable,
            Notice::MonitorChanged("x".into()),
            Notice::MonitorUnavailable("x".into()),
            Notice::NoPresets,
            Notice::HotkeyBusy("x".into()),
            Notice::RecordingStarted,
            Notice::Finishing(3),
        ];
        assert!(errors.iter().all(Notice::is_error));
        assert!(others.iter().all(|n| !n.is_error()));
    }

    #[test]
    fn only_saved_files_open() {
        let n = Notice::Saved("C:/v/a.mp4".into());
        assert_eq!(n.opens_file(), Some(Path::new("C:/v/a.mp4")));
        let n = Notice::RecordingInterrupted("C:/v/b.mp4".into());
        assert_eq!(n.opens_file(), Some(Path::new("C:/v/b.mp4")));
        assert_eq!(Notice::NoPresets.opens_file(), None);
    }
}
