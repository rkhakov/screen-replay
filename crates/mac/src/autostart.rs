use std::path::Path;

/// Whether the LaunchAgent file `plist` exists but starts a program other
/// than `exe`, e.g. after an update renamed the executable. The autostart
/// plugin checks only that the file exists.
pub fn launch_agent_is_stale(plist: &Path, exe: &Path) -> bool {
    let exe = exe
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    std::fs::read_to_string(plist).is_ok_and(|s| !s.contains(&format!("<string>{exe}</string>")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_only_when_the_agent_starts_another_program() {
        let plist = std::env::temp_dir().join(format!("sr-agent-{}.plist", std::process::id()));
        let _ = std::fs::remove_file(&plist);
        let new = Path::new("/Applications/A & B.app/Contents/MacOS/screen-replay");
        assert!(!launch_agent_is_stale(&plist, new), "no file");

        std::fs::write(
            &plist,
            "<array><string>/Applications/A &amp; B.app/Contents/MacOS/screen-record</string></array>",
        )
        .unwrap();
        assert!(launch_agent_is_stale(&plist, new));

        std::fs::write(
            &plist,
            "<array><string>/Applications/A &amp; B.app/Contents/MacOS/screen-replay</string></array>",
        )
        .unwrap();
        assert!(!launch_agent_is_stale(&plist, new));
        std::fs::remove_file(&plist).unwrap();
    }
}
