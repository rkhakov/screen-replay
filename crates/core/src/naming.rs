use chrono::NaiveDateTime;
use std::path::{Path, PathBuf};

fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    // Windows forbids trailing dots/spaces in names.
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        "record".into()
    } else {
        cleaned
    }
}

/// `<preset>_YYYY-MM-DD_HH-MM-SS.mp4`
pub fn file_name(preset_name: &str, started: NaiveDateTime) -> String {
    format!(
        "{}_{}.mp4",
        sanitize(preset_name),
        started.format("%Y-%m-%d_%H-%M-%S")
    )
}

/// Returns `dir/file_name`, or with `_2`, `_3`, ... before the extension if taken.
pub fn unique_path(dir: &Path, file_name: &str) -> PathBuf {
    let first = dir.join(file_name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(file_name);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = p.extension().map(|s| s.to_string_lossy().into_owned());
    let mut n = 2u32;
    loop {
        let candidate = match &ext {
            Some(e) => format!("{stem}_{n}.{e}"),
            None => format!("{stem}_{n}"),
        };
        let path = dir.join(candidate);
        if !path.exists() {
            return path;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d)
            .unwrap()
            .and_hms_opt(h, mi, s)
            .unwrap()
    }

    #[test]
    fn file_name_format() {
        assert_eq!(
            file_name("Браузер", dt(2026, 12, 5, 14, 30, 12)),
            "Браузер_2026-12-05_14-30-12.mp4"
        );
    }

    #[test]
    fn file_name_sanitizes() {
        assert_eq!(
            file_name("a/b:c?*", dt(2026, 12, 5, 14, 30, 12)),
            "a_b_c___2026-12-05_14-30-12.mp4"
        );
        assert!(file_name("  ", dt(2026, 12, 5, 14, 30, 12)).starts_with("record_"));
        assert!(file_name("a\u{1}b", dt(2026, 12, 5, 14, 30, 12)).starts_with("a_b_"));
    }

    #[test]
    fn unique_path_adds_suffix() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unique_path(dir.path(), "X.mp4"), dir.path().join("X.mp4"));
        std::fs::write(dir.path().join("X.mp4"), b"").unwrap();
        assert_eq!(unique_path(dir.path(), "X.mp4"), dir.path().join("X_2.mp4"));
        std::fs::write(dir.path().join("X_2.mp4"), b"").unwrap();
        assert_eq!(unique_path(dir.path(), "X.mp4"), dir.path().join("X_3.mp4"));
    }
}
