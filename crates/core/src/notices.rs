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
    SaveFailed(String),
    MonitorChanged(String),
    NoPresets,
    /// Hotkeys that could not be registered, joined with ", ".
    HotkeyBusy(String),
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
            Notice::Saved(p) => {
                let name = p
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.to_string_lossy().into_owned());
                format!("Запись сохранена: {name}")
            }
            Notice::SaveFailed(e) => format!("Не удалось сохранить запись: {e}"),
            Notice::MonitorChanged(n) => {
                format!("Монитор пресета «{n}» изменился — настройте заново")
            }
            Notice::NoPresets => "Нет активного пресета — создайте его в настройках".into(),
            Notice::HotkeyBusy(keys) => format!("Хоткей занят: {keys}"),
        }
    }

    /// Path to open when the user clicks the notification.
    pub fn opens_file(&self) -> Option<&Path> {
        match self {
            Notice::Saved(p) => Some(p.as_path()),
            _ => None,
        }
    }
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
            Notice::NoPresets.text(),
            "Нет активного пресета — создайте его в настройках"
        );
        assert_eq!(
            Notice::HotkeyBusy("Ctrl+Shift+F9, Ctrl+Shift+F11".into()).text(),
            "Хоткей занят: Ctrl+Shift+F9, Ctrl+Shift+F11"
        );
    }

    #[test]
    fn only_saved_opens_file() {
        let n = Notice::Saved("C:/v/a.mp4".into());
        assert_eq!(n.opens_file(), Some(Path::new("C:/v/a.mp4")));
        assert_eq!(Notice::NoPresets.opens_file(), None);
    }
}
