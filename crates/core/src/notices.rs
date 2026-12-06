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
    /// Saving failed; the detail (usually an OS error) follows the Russian text.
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
    /// Hotkeys that could not be registered, joined with ", ".
    HotkeyBusy(String),
    RecordingStarted,
    /// Stopped; the post-roll still has this many seconds to go.
    Finishing(u32),
}

impl Notice {
    pub fn text(&self) -> String {
        match self {
            Notice::PresetNotFound(n) => format!("Пресет «{n}» не нашёл окно — настройте заново"),
            Notice::PresetFound(n) => format!("Пресет «{n}» нашёл окно"),
            Notice::PresetSwitched(n) => format!("Активный пресет: {n}"),
            Notice::SwitchBlocked => "Идёт запись — пресет можно сменить после сохранения".into(),
            Notice::Minimized => "Окно свёрнуто — на записи его не видно".into(),
            Notice::WindowClosed(n) => format!("Окно пресета «{n}» закрыто"),
            Notice::ResizeRestart => "Размер окна изменился — запас «до» набирается заново".into(),
            Notice::Saved(p) => format!("Запись сохранена: {}", file_label(p)),
            Notice::RecordingInterrupted(p) => format!(
                "Запись прервана из-за ошибки кодировщика, сохранено до момента сбоя: {}",
                file_label(p)
            ),
            Notice::SaveFailed(e) => format!("Не удалось сохранить запись: {e}"),
            Notice::NoFrames => "Не удалось сохранить запись: нет кадров для записи".into(),
            Notice::EncoderFailed => "Не удалось сохранить запись: ошибка кодировщика видео".into(),
            Notice::EncoderUnavailable => {
                "Не удалось запустить кодировщик видео — запись недоступна, повторяю попытки".into()
            }
            Notice::MonitorChanged(n) => {
                format!("Монитор пресета «{n}» изменился — настройте заново")
            }
            Notice::MonitorUnavailable(n) => format!("Монитор пресета «{n}» недоступен"),
            Notice::NoPresets => "Нет активного пресета — создайте его в настройках".into(),
            Notice::HotkeyBusy(keys) => format!("Хоткей занят: {keys}"),
            Notice::RecordingStarted => "Запись началась".into(),
            Notice::Finishing(n) => format!("Остановлено — дописываю ещё {n} с"),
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

    #[test]
    fn notice_texts() {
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
    }

    #[test]
    fn notice_texts_new() {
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
