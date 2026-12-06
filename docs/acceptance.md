# Screen Replay acceptance checklist

Legend: [x] verified automatically by Claude; [ ] verified by the user.

## Build and automated checks
- [x] `cargo fmt --all`, `cargo clippy --workspace --all-targets` and `--release`: no warnings.
- [x] `cargo test --workspace`: all tests green (61 app + 103 sr-core + 34 engine + 23 sr-win, 1 ignored + 5 capture + 6 display + 7 encoder + 4 thumbnail + 5 windows_list).
- [x] `cargo tauri build`: the NSIS installer was built (path from the repository root) `target/release/bundle/nsis/Screen Replay_0.1.0_x64-setup.exe` (2.39 MiB). The installer was NOT run on this machine.
- [x] The release build uses the AUMID `com.screenrecord.app`, the debug build uses the PowerShell AUMID (checked in the code and by building both profiles).

## Installer
- [ ] Verified by the user: installing from `Screen Replay_0.1.0_x64-setup.exe` finishes without errors, and a "Screen Replay" shortcut appears in the Start menu.
- [ ] Verified by the user: launching from the Start menu puts an icon in the tray, and the settings window opens from the tray.
- [ ] Verified by the user: uninstalling through "Apps" removes the app and the shortcut.
- [ ] Verified by the user: the first launch (no `%APPDATA%\ScreenRecord\settings.json`, or no presets in it) opens the settings window right away.
- [ ] Verified by the user: the diagnostic log is written to `%APPDATA%\ScreenRecord\screen-record.log` (at 1 MB it is rotated to `screen-record.log.old`).

## Notifications and playback
- [ ] Verified by the user: the toast is shown under the name "Screen Replay"; clicking it opens File Explorer with the file selected. Release toasts appear only for the installed app (a Start menu shortcut is required); an exe launched straight from `target/` shows no toasts, which is not a defect.
- [ ] Verified by the user: the clip plays in Movies & TV, Edge and Chrome.
- [ ] Verified by the user: the duration in the file properties (File Explorer / Movies & TV) matches the expected N + recording + M to within one frame (one frame shorter is a known quirk, not a defect).
- [ ] Verified by the user: after the process is killed in the middle of a recording, the file still opens and plays.

## Tray and settings
- [ ] Verified by the user: the tray menu, the icons (normal and "recording") and the "Exit" item (the process ends).
- [ ] Verified by the user: a tray menu that is open when the state changes (start/stop/tail/preset change) updates correctly.
- [ ] Verified by the user: `pick_folder` opens the folder picker and saves the chosen path.
- [ ] Verified by the user: autostart can be switched on and off, and after signing out and back in the app starts in the tray.
- [ ] Verified by the user: a second launch does not create a second instance and shows the settings window instead.
- [ ] Verified by the user: switching the preset by hotkey and from the tray works; switching is refused during a recording.

## Capture
- [ ] Verified by the user: there is no yellow capture border; the cursor flag turns the cursor in the clip on and off.
- [ ] Verified by the user: the region selection overlay is correct at DPI other than 100% and on every monitor.
- [ ] Verified by the user: moving the recorded window to another monitor: recording continues.
- [ ] Verified by the user: a window covered by another window is recorded normally.
- [ ] Verified by the user: a minimized window gives a toast, and the clip holds the last frame.
- [ ] Verified by the user: a window closed during recording: the file is saved and a toast appears; when the window is opened again, a "Preset “…” found its window" toast appears and the binding is restored.
- [ ] Verified by the user: a resize outside a recording gives a toast, and the next clip has the new size without padding.
- [ ] Verified by the user: a resize during a recording: the clip keeps its original size and padding is added.
- [ ] Verified by the user: in a browser, switching tabs does not affect the binding.
- [ ] Verified by the user: recording a 4K and an ultrawide monitor (for example 5120×1440) works (the frame is scaled down to at most 4096 wide) with no encoder errors; note the idle CPU in the report.
- [ ] Verified by the user: sleep/wake of the computer while the buffer is filling (N > 0): after waking the buffer is filled again and the next recording is saved.
- [ ] Verified by the user: a "Region" preset after the monitor resolution changes: a toast "The monitor of preset “…” changed"; after the region is set up again, recording works.

## Load
- [ ] Verified by the user: with N=0, Task Manager shows no idle load (CPU about 0%).
- [ ] Verified by the user: with N=60, note the idle CPU on a static window in the report (value: ____ %).

## Recording indication
- [x] The pill is excluded from capture (`WDA_EXCLUDEFROMCAPTURE`, affinity 0x11): it is not in the monitor clip (checked by Claude on the clip frames, task 3).
- [ ] Verified by the user: the pill in each of the four corners (Settings → Indicators → Corner) appears in the chosen corner of the monitor being recorded, inset from the edge, and does not cover the taskbar.
- [ ] Verified by the user: with several monitors the pill appears on the monitor of the recorded window / monitor / region, not on the primary one.
- [ ] Verified by the user: the pill is absent from the clips of the "Region" and "Monitor" presets, even when it sits right inside the recorded area.
- [ ] Verified by the user: the pill looks like "REC mm:ss" (red), after stop "Finishing… m:ss" (yellow, counting down), then "Saved" (green) for 2 s; the pill does not take focus and does not block clicks.
- [ ] Verified by the user: with the "REC indicator" switch off the pill does not appear; switching it off during a recording removes it at once.
- [ ] Verified by the user: the toast switches "Recording started", "Recording is stopping", "Recording saved" each turn off only their own notification; error notifications always arrive.
- [ ] Verified by the user: with "Sound cue" on there is a short sound at start and at stop; with it off, silence.
- [ ] Verified by the user: the tray icon is normal, red during recording, and yellow (with the title "Finishing…") while the tail is being recorded.
- [ ] Verified by the user: the pill is not in Alt+Tab (or on the taskbar) during recording, during the tail, or while "Saved" is shown.
- [ ] Verified by the user: notifications do not end up in the monitor/region clip: with the pill on, the "Recording started" and "Stopped — recording … s more" toasts are not shown for the "Monitor" and "Region" presets (they are shown for "Window"); with the pill off they are shown; the "Recording saved: …" toast always arrives when it is enabled.
- [ ] Verified by the user: the pill corner preview: outside a recording, changing the corner or switching "REC indicator" on shows "Indicator preview" for about 2 s in the chosen corner of the active preset's monitor; during a recording the pill moves to the new corner at once (or appears when switched on) and the "REC" / "Finishing…" counter keeps running without restarting.

## Settings window
- [x] The Presets / Recording / Indicators / Hotkeys / General sections in the light and dark theme, minimum window size 760×520 with no overlap (checked by Claude on screenshots of an isolated instance).
- [x] Autosave: editing a field is written to `settings.json` after about 0.4 s, the status goes "Saving…" → "Saved"; an invalid "Frames per second" (0) is highlighted, the status shows "Some settings have errors", the value does not reach the file, and the other fields are saved (checked by Claude on the settings file).
- [x] During a recording: the banner "Recording in progress — changes are unavailable until it ends", the recording fields are locked with a hint; "Indicators" and "Theme" can be changed and are saved (checked by Claude); "Language" and "Log" stay available too (the "Language" switch during a recording is in the Language block below).
- [ ] Verified by the user: "Theme": "Light" and "Dark" recolor the window (and its title bar) at once, "System" follows the Windows theme and switches live when the theme is changed in Windows Settings.
- [ ] Verified by the user: the region selection overlay is readable in both themes (hint, frame, size).
- [ ] Verified by the user: "Add" → Window / Region / Monitor, "Edit", "Delete" (with confirmation) and "Make active" are saved at once, with no "Save" button; after closing and reopening the window everything is still there.
- [ ] Verified by the user: "Log" → "Open folder" opens File Explorer with `screen-record.log` selected.
- [ ] Verified by the user: keyboard control: Tab shows the focus, arrows switch sections and the corner/theme, space toggles the switches.

## Language
- [ ] Verified by the user: with "Language" set to "System", the app is in Russian only when the Windows display language is Russian, and in English on any other Windows UI language.
- [ ] Verified by the user: switching the language in Settings → General changes the open pages, the tray menu and the settings window title at once, with no restart.
- [ ] Verified by the user: switching the language during a recording leaves the recording untouched, and the next toast comes in the new language.
- [ ] Verified by the user: the region selection overlay hint is in the chosen language.
- [ ] Verified by the user: the pill text ("REC mm:ss", "Finishing… m:ss", "Saved", "Indicator preview") fits in the pill in both languages.
- [ ] Verified by the user: an old `settings.json` without a `language` key loads with "Language" set to "System".

# macOS

Same legend. Everything below is run on macOS 14 or later, with the bundle built by `cargo tauri build` (see README). Windows-only checks above are not repeated here; each macOS item mirrors the Windows one named in its section.

## Build and bundle
- [x] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass on macOS.
- [ ] Verified by the user: `CI=true cargo tauri build --target universal-apple-darwin` produces `Screen Replay.app` and the `.dmg`; `lipo -archs` on the binary shows `x86_64 arm64`; `codesign -dv` shows the signature. (`CI=true` skips the Finder window styling of the `.dmg`; without it the build waits for the "Terminal wants to control Finder" prompt.)
- [ ] Verified by the user: the bundle `Info.plist` has `LSMinimumSystemVersion` 14.0, `LSUIElement` and `NSScreenCaptureUsageDescription` (`plutil -p "Screen Replay.app/Contents/Info.plist"`).
- [ ] Verified by the user: with `APPLE_SIGNING_IDENTITY="Screen Replay Dev"` the build is signed with that certificate and the Screen Recording permission survives a rebuild.

## Installation and first launch
- [ ] Verified by the user: Gatekeeper first launch: on a Mac that downloaded the `.dmg`, the app opens after `xattr -cr "/Applications/Screen Replay.app"` (any macOS version); on macOS 15 and later also via System Settings → Privacy & Security → "Screen Replay was blocked…" → Open Anyway (right-click → Open does not work there); on macOS 14 also via right-click → Open → Open. After installing a new build, macOS may ask for the Screen Recording permission again.
- [ ] Verified by the user: the app has no Dock icon; its icon is in the menu bar and the settings window opens from the tray menu.
- [ ] Verified by the user: the first launch with no `~/Library/Application Support/ScreenRecord/settings.json` opens the settings window right away; the log is written next to it.
- [ ] Verified by the user: the first launch shows the macOS prompt to allow notifications.
- [ ] Verified by the user: the default hotkeys are `Cmd+Shift+F9`, `Cmd+Shift+F10` and `Cmd+Shift+F11` (F-keys may need Fn on a MacBook); the hotkey fields show `Cmd` and `Option`, never `Super` or `Alt`, and a hotkey recorded with Cmd or Option still works after restarting the app.
- [ ] Verified by the user: autostart can be switched on and off (Login Items), and after logging out and in the app starts in the menu bar.
- [ ] Verified by the user: a second launch does not create a second instance and shows the settings window instead.

## Screen Recording permission
- [ ] Verified by the user: `tccutil reset ScreenCapture com.screenrecord.app`, then launching the app: the system permission prompt appears, the settings window shows the permission banner, "Open System Settings" opens Privacy & Security → Screen Recording, and after granting, "Restart Screen Replay" relaunches the app and the banner is gone.
- [ ] Verified by the user: without the permission, a window preset reads as "not found" and the banner explains why; nothing crashes.
- [ ] Verified by the user: with a preset bound and a pre-roll above 0 the menu-bar recording indicator is shown by macOS; with the pre-roll 0 and no recording it is not.

## Recording and playback
- [ ] Verified by the user: live hotkey Start/Stop: the clip is saved as an `.mp4`, plays in QuickTime Player, and starts N seconds before the Start press (the pre-roll) and ends M seconds after Stop.
- [ ] Verified by the user: the duration in QuickTime (Show Movie Inspector) matches the expected N + recording + M to within one frame, plus a known shortfall: on macOS the last ~4 frames (≈130 ms at 30 fps) still in flight in the VideoToolbox encoder at Stop are not in the file (encoder latency; the encoder trait has no flush).
- [ ] Verified by the user: after the process is killed in the middle of a recording, the file still opens and plays.
- [ ] Verified by the user: the "Saved" banner appears after a recording, and clicking it reveals the file in Finder.
- [ ] Verified by the user: the "Recording saved" notification appears under the name "Screen Replay"; clicking it reveals the file in Finder.
- [ ] Verified by the user: the notification switches ("Recording started", "Recording is stopping", "Recording saved") each turn off only their own notification; error notifications always arrive.
- [ ] Verified by the user: with "Sound cue" on there is a short sound at start and at stop; with it off, silence.
- [ ] Verified by the user: the menu-bar icon is normal, red during recording, and yellow with the title "Finishing…" during the tail.
- [ ] Verified by the user: switching the preset by hotkey and from the tray works; switching is refused during a recording.

## Window picker and presets
- [ ] Verified by the user: the window picker shows a preview and an app icon for each open window.
- [ ] Verified by the user: a window preset re-binds about 1 s after its app is reopened, and the "found its window" notice appears.
- [ ] Verified by the user: a window closed during recording: the file is saved and a notice appears.
- [ ] Verified by the user: moving the recorded window to another display: recording continues.
- [ ] Verified by the user: a window covered by another window is recorded normally; a minimized window gives a notice and the clip holds the last frame.
- [ ] Verified by the user: a window resize outside a recording gives a notice, and the next clip has the new size without padding.
- [ ] Verified by the user: a window resize during a recording: the clip keeps its original size and padding is added.
- [ ] Verified by the user: the region selection overlay is correct on Retina and non-Retina displays and on every display.

## Indicators
- [ ] Verified by the user: the pill is not visible in the recordings (window, region and display presets), even when it sits inside the recorded area.
- [ ] Verified by the user: the pill appears in the chosen corner of the display being recorded, in each of the four corners, and does not take focus or block clicks.
- [ ] Verified by the user: the pill shows "REC mm:ss", then "Finishing… m:ss", then "Saved"; with "REC indicator" off it does not appear.
- [ ] Verified by the user: notifications do not end up in the display/region clip when the pill is on (same rule as on Windows).

## Settings window and language
- [ ] Verified by the user: the settings sections, autosave, locked fields during a recording, the light/dark/system theme following System Settings, and keyboard control work as in the Windows section.
- [ ] Verified by the user: "Log" → "Open folder" reveals `screen-record.log` in Finder.
- [ ] Verified by the user: "Language" → "System" follows the macOS language (Russian only when it is Russian); switching the language changes the open pages and the tray menu at once, and the hotkey hint names Cmd, Option, Ctrl and Shift.
