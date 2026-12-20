# Installation

[Back to README](../README.md)

## Requirements

**Windows**

- Windows 10 (version 2004 or later) or Windows 11. Windows Graphics Capture is required; the recording pill relies on a capture-exclusion flag that Windows 10 supports from version 2004.

**macOS**

- macOS 14 (Sonoma) or later, on Apple Silicon or Intel. The window picker previews need `SCScreenshotManager`, which arrived in macOS 14.
- The Screen Recording permission (see [Install](#install)). Screen Replay runs as a menu-bar app with no Dock icon.

## Install

Download the latest installer from the [Releases page](https://github.com/rkhakov/screen-replay/releases).

**Windows.** Run `Screen-Replay_<version>_x64-setup.exe`. The installer is not code-signed, so SmartScreen may warn about an unknown publisher: click More info → Run anyway. Screen Replay starts in the system tray.

**macOS.**

1. Open `Screen-Replay_<version>_universal.dmg` and drag Screen Replay to Applications.
2. The app is not notarized by Apple, so macOS blocks the first launch. Use one of these:
   - Any macOS version: open Terminal, run `xattr -cr "/Applications/Screen Replay.app"`, then open the app normally.
   - macOS 15 (Sequoia) or later: open the app once and dismiss the warning. Then open System Settings → Privacy & Security, find "Screen Replay was blocked…", click Open Anyway and confirm. (On macOS 15 right-click → Open no longer works for this.)
   - macOS 14 (Sonoma): right-click (or Control-click) the app in Applications, choose Open, then Open again in the dialog.
3. The app appears in the menu bar. When it asks for the Screen Recording permission (or shows the banner in its settings window), click "Open System Settings", switch Screen Replay on in Privacy & Security → Screen Recording, and then click "Restart Screen Replay" in the banner. macOS applies a new permission only after the app restarts. After an update macOS may ask for the permission again.
4. Allow notifications when macOS asks, if you want toasts.

While a preset is bound and the pre-roll is above 0, the app captures the screen all the time to fill the pre-roll, so macOS shows its screen-recording indicator in the menu bar. On macOS 15 and later the system also asks from time to time whether Screen Replay may keep recording. Set the pre-roll to 0 to stop capture while you are not recording.

## Upgrading from 0.1.0

Version 0.1.0 used the old name `ScreenRecord` for its folders and app identifier. Newer versions use `Screen Replay` and do not move the old data, so upgrade in this order:

1. Quit Screen Replay from the tray or menu-bar icon.
2. To keep your settings, copy `settings.json` from the old folder to the new one (create it if needed):
   - Windows: from `%APPDATA%\ScreenRecord` to `%APPDATA%\Screen Replay`
   - macOS: from `~/Library/Application Support/ScreenRecord` to `~/Library/Application Support/Screen Replay`
3. On Windows, uninstall 0.1.0 before you run the new installer. Installing over it can leave the old program behind and stop notifications from appearing.
4. Install the new version. On macOS, grant the Screen Recording permission again, restart the app, and allow notifications again if you want toasts. If the Screen Recording list shows two Screen Replay entries, remove the old one with the − button.

Your clips stay where they are. If you copied the settings, new clips keep going to the folder set there.

## Uninstall

**Windows.** Uninstall Screen Replay in Settings → Apps.

**macOS.** Quit the app, then run `scripts/uninstall-macos.sh` from a copy of this repository. It moves the app, its settings and its caches to the Trash and resets the Screen Recording permission. Your clips stay unless you add `--clips`; `--dry-run` only lists what would be removed.
