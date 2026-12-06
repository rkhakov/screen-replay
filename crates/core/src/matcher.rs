use crate::platform::{WindowId, WindowInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchResult {
    Unique(WindowId),
    NotFound,
    Ambiguous(usize),
}

fn file_name_lower(exe: &str) -> String {
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    name.to_lowercase()
}

/// Finds the window for a preset target: exe file name equal (case-insensitive)
/// and title containing `title_contains` (case-insensitive; empty matches any).
pub fn match_window(exe_name: &str, title_contains: &str, windows: &[WindowInfo]) -> MatchResult {
    let exe = file_name_lower(exe_name);
    let needle = title_contains.to_lowercase();
    let mut found = windows.iter().filter(|w| {
        file_name_lower(&w.exe_name) == exe && w.title.to_lowercase().contains(&needle)
    });
    match (found.next(), found.next()) {
        (None, _) => MatchResult::NotFound,
        (Some(w), None) => MatchResult::Unique(w.id),
        (Some(_), Some(_)) => MatchResult::Ambiguous(2 + found.count()),
    }
}

/// Window title without the trailing " - <app name>" / " — <app name>" part.
pub fn suggest_title_part(title: &str) -> String {
    let title = title.trim();
    let cut = [" - ", " — "]
        .iter()
        .filter_map(|sep| title.rfind(sep))
        .max();
    match cut {
        Some(i) => title[..i].trim().to_string(),
        None => title.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: isize, exe: &str, title: &str) -> WindowInfo {
        WindowInfo {
            id: WindowId(id),
            exe_name: exe.into(),
            title: title.into(),
        }
    }

    #[test]
    fn unique_match() {
        let ws = [w(1, "chrome.exe", "A - Chrome"), w(2, "notepad.exe", "A")];
        assert_eq!(
            match_window("chrome.exe", "A", &ws),
            MatchResult::Unique(WindowId(1))
        );
    }

    #[test]
    fn exe_case_insensitive() {
        let ws = [w(1, "chrome.exe", "x")];
        assert_eq!(
            match_window("Chrome.EXE", "", &ws),
            MatchResult::Unique(WindowId(1))
        );
        assert_eq!(
            match_window(r"C:\Program Files\Google\Chrome.EXE", "", &ws),
            MatchResult::Unique(WindowId(1))
        );
    }

    #[test]
    fn title_substring_case_insensitive_cyrillic() {
        let ws = [w(1, "chrome.exe", "Мой проект - Chrome")];
        assert_eq!(
            match_window("chrome.exe", "ПРОЕКТ", &ws),
            MatchResult::Unique(WindowId(1))
        );
    }

    #[test]
    fn two_matches_is_ambiguous() {
        let ws = [w(1, "chrome.exe", "a"), w(2, "chrome.exe", "ab")];
        assert_eq!(
            match_window("chrome.exe", "a", &ws),
            MatchResult::Ambiguous(2)
        );
    }

    #[test]
    fn no_match() {
        let ws = [w(1, "chrome.exe", "a")];
        assert_eq!(
            match_window("chrome.exe", "zzz", &ws),
            MatchResult::NotFound
        );
        assert_eq!(match_window("other.exe", "", &ws), MatchResult::NotFound);
    }

    #[test]
    fn empty_title_part_matches_exe_only() {
        let ws = [w(1, "chrome.exe", "a"), w(2, "notepad.exe", "b")];
        assert_eq!(
            match_window("notepad.exe", "", &ws),
            MatchResult::Unique(WindowId(2))
        );
    }

    #[test]
    fn suggest_strips_app_suffix() {
        assert_eq!(
            suggest_title_part("Docs — My project - Google Chrome"),
            "Docs — My project"
        );
        assert_eq!(
            suggest_title_part("Docs - My project — Chrome"),
            "Docs - My project"
        );
        assert_eq!(suggest_title_part("  Notepad  "), "Notepad");
        assert_eq!(suggest_title_part("  Блокнот  "), "Блокнот");
    }
}
