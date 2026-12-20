<div align="center">

<img src="docs/images/icon.png" width="112" alt="Screen Replay icon">

# Screen Replay

A tray screen recorder for Windows and macOS that keeps the last minute in memory, so a clip can start before you press the button.

</div>

<p align="center"><a href="promo/screen-replay-promo-desktop.mp4"><img src="docs/images/promo-cover.jpg" width="800" alt="Promo video: click to play"></a></p>

## What it is for

Interesting things on screen tend to happen before you think of recording them: a bug that shows up once, a moment in a game, a glitch in a video call. Screen Replay keeps a rolling buffer of the last N seconds of a window, a region or a monitor. When you press the Start hotkey, the clip begins N seconds in the past. When you press Stop, it keeps recording for a few more seconds, then saves an MP4. Nothing to open, nothing to set up each time: it sits in the tray and waits.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/settings-dark.png">
  <img src="docs/images/settings-light.png" width="760" alt="The Screen Replay settings window with three presets: a window, a monitor and a region">
</picture>

## Features

**Recording starts before you press Start.** The pre-roll keeps up to 300 seconds in memory (60 by default) and goes into the clip. The post-roll records up to 300 more seconds after you press Stop. Set either to 0 to turn it off. The Recording page shows how much RAM the buffer will take.

**You choose what to record, and save it as a preset.** A preset is a single window (matched by its app and part of its title), a rectangle on a monitor, or a whole monitor. Exactly one preset is active. When you add a window, open windows are shown as snapshot cards; for a region, you drag a rectangle over the screen (64×64 pixels at least). If a window preset matches no window, or more than one, Screen Replay tells you and records nothing.

**Global hotkeys.** Start, stop and switch to the next preset from any app. All three can be changed in Settings.

**You can see that it is recording, and your clips can't.** A small pill in a corner of the monitor shows `REC` with the elapsed time, the post-roll countdown and then "Saved". The pill is excluded from screen capture, so it never appears in a recording. The tray icon has three states (idle, recording, finishing the tail). Notifications for started, stopping and saved, and a start/stop sound, are optional.

**Files survive a crash.** Clips are H.264 in fragmented MP4, so a crash or power loss leaves a playable file missing at most the last second or two. Frame rate is 1–60 fps (30 by default), with or without the mouse pointer. Files are named `<preset>_YYYY-MM-DD_HH-MM-SS.mp4` and go to `Videos\Screen Replay` on Windows and `~/Movies/Screen Replay` on macOS. There is no audio.

**Light and dark, English and Russian.** Theme (System, Light, Dark) and language (System, English, Русский) switch live, without a restart. Settings are saved as you change them. Start at login is available and off by default.

See [Features and behaviour](docs/usage.md) for the details, including where settings and logs are stored.

## Hotkeys

| Action | Windows | macOS |
|---|---|---|
| Start recording (the pre-roll is included) | `Ctrl+Shift+F9` | `Cmd+Shift+F9` |
| Stop recording (the post-roll follows) | `Ctrl+Shift+F10` | `Cmd+Shift+F10` |
| Switch to the next preset | `Ctrl+Shift+F11` | `Cmd+Shift+F11` |

These are the defaults; change them in Settings → Hotkeys. On MacBooks the F-keys may need `Fn`.

## Install

Requires Windows 10 (version 2004 or later), Windows 11, or macOS 14 or later (Apple Silicon or Intel).

Download the latest installer from the [Releases page](https://github.com/rkhakov/screen-replay/releases).

- **Windows:** run `Screen-Replay_<version>_x64-setup.exe`. The installer is not code-signed; if SmartScreen warns, click More info → Run anyway.
- **macOS:** open `Screen-Replay_<version>_universal.dmg` and drag Screen Replay to Applications. The app is not notarized, so macOS blocks the first launch: run `xattr -cr "/Applications/Screen Replay.app"` in Terminal, then open the app. Grant the Screen Recording permission when asked and restart the app.

See [Installation](docs/install.md) for other ways past the first-launch block and for macOS permissions. If you have version 0.1.0, read [Upgrading from 0.1.0](docs/install.md#upgrading-from-010) first.

## Build and run

You need the stable Rust toolchain and the Tauri CLI 2 (`cargo install tauri-cli --version "^2" --locked`). On Windows also the Visual Studio C++ build tools; on macOS the Xcode Command Line Tools (`xcode-select --install`).

Run a development build from the repository root:

```bash
cargo tauri dev
```

Build the installer on Windows (`target/release/bundle/nsis/`):

```bash
cargo tauri build
```

Build a universal `.app` and `.dmg` on macOS (`target/universal-apple-darwin/release/bundle/`):

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
CI=true cargo tauri build --target universal-apple-darwin
```

Check a change the way CI does:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

See [Build from source](docs/building.md) for signing on macOS, so the Screen Recording permission survives rebuilds.

## Project layout

| Path | What is there |
|---|---|
| `crates/core` | `sr-core`: the OS-independent logic: settings, window matching, ring buffer, fragmented MP4 writer, recording state machine, localization. Tested on fakes. |
| `crates/win` | `sr-win`: Windows Graphics Capture, the Media Foundation H.264 encoder, window and monitor lists, toasts, sounds. |
| `crates/mac` | `sr-mac`: the same surface on macOS: ScreenCaptureKit, VideoToolbox, window and display lists, notifications, sounds. |
| `app/src-tauri` | The Tauri 2 app: tray, hotkeys, commands, windows. OS calls go through `platform.rs`. |
| `app/ui` | The settings window, the REC pill and the region picker: plain HTML, CSS and JavaScript, no bundler. |
| `app/ui-mock` | A stand-in for the Rust side, to open the settings page in a browser. |
| `locales` | UI texts: `en.json` and `ru.json`. |
| `promo` | The two promo videos and the code that generates them. |
| `docs` | Usage, installation, building, development and release notes. |

## Translations

UI texts live in flat `key → text` JSON files in `locales/`, with `{name}` placeholders. English (`en.json`) is the source of truth. A key ending in `@macos` overrides that text on macOS, e.g. to say "Finder" instead of "File Explorer". The tests compare every language with English and fail when a file is missing a key, has an extra one or uses different placeholders, so CI catches a half-done translation. At run time a missing text falls back to English. [Adding a language](docs/development.md#adding-a-language) lists the steps.

## About the video

There are two promo videos, both made by code in [`promo/`](promo) with no stock assets:

- [`screen-replay-promo-desktop.mp4`](promo/screen-replay-promo-desktop.mp4), the one above: a desktop drawn in code where a cursor goes through the tray menu, the settings and the region picker. `promo-desktop.swift` animates it; `music-desktop.swift` synthesizes its lo-fi soundtrack in A♭ major, with soft clicks on the cursor's clicks.
- [`screen-replay-promo-kinetic.mp4`](promo/screen-replay-promo-kinetic.mp4): kinetic typography on colour fields, with the app windows as proof. `promo-kinetic.swift` animates it; `music-kinetic.swift` synthesizes its nu-disco soundtrack in E minor.
- `demo_canvas.swift` draws the sunset picture that stands in for screen content.

The generators animate real captures of the app windows and encode the MP4 with AVFoundation. The commands are at the top of each file.

## Contributing

Contributions are welcome. Open an issue to discuss larger changes first. Before sending a pull request, run the three CI checks above, keep user-visible text in the locale files rather than in string literals, and keep the locale files in sync.

## License

[MIT](LICENSE)
