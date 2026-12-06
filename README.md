# Screen Replay

Screen Replay is a screen recorder for Windows and macOS that remembers what just happened. It keeps a rolling pre-roll buffer in memory, so when you press the "Start recording" hotkey the clip begins N seconds *before* the press. After "Stop recording" it keeps recording for M more seconds (the post-roll tail), so the moment you wanted is not lost.

It is a small tray app built with Rust and Tauri 2. Clips are saved as MP4 (H.264, no audio).

## Features

- **Three kinds of target, saved as presets:** a single window, a screen region, or a whole monitor. Exactly one preset is active. Screen Replay never guesses: if a window preset matches no window, or more than one, it tells you and records nothing.
- **Pre-roll and post-roll:** up to 300 s each, shared by all presets. Set either to 0 to turn it off; with a pre-roll of 0 nothing is captured while you are not recording.
- **Global hotkeys:** start, stop and switch to the next preset (defaults `Ctrl+Shift+F9`, `Ctrl+Shift+F10` and `Ctrl+Shift+F11`; on macOS `Cmd+Shift+F9`, `Cmd+Shift+F10` and `Cmd+Shift+F11`, and on MacBooks the F-keys may need Fn), all configurable. In the hotkey editor on a Mac the Command key is shown as `Cmd` and Alt as `Option`.
- **Recording indicators:** a small on-screen pill shows "REC", the post-roll countdown and "Saved". The pill is excluded from screen capture, so it never ends up in your clips. Optional toast notifications (started, stopping, saved) and optional start/stop sounds.
- **Tray icon with three states:** idle, recording, and finishing the tail. The tray menu switches presets and starts or stops recording.
- **Window picker with previews:** when you create a window preset, open windows are shown as a grid of snapshot cards, like Alt+Tab.
- **Themes:** System, Light or Dark, switched live.
- **Languages:** English and Russian, selectable in Settings → General (System, English, Русский). A change applies at once, without a restart.
- **Crash-tolerant files:** clips are written as fragmented MP4, so a crash or power loss leaves a playable file that lacks at most the last second or two.
- Settings changes are saved automatically. Autostart at login is available and off by default.

Screen Replay does not record audio.

## Requirements

**Windows**

- Windows 10 (version 2004 or later) or Windows 11. Windows Graphics Capture is required; the recording pill relies on a capture-exclusion flag that Windows 10 supports from version 2004.
- To build from source: the Rust toolchain (stable, MSVC) with the Visual Studio C++ build tools, and the Tauri CLI (`cargo install tauri-cli --version "^2" --locked`; release builds use 2.13.0).

**macOS**

- macOS 14 (Sonoma) or later, on Apple Silicon or Intel. The window picker previews need `SCScreenshotManager`, which arrived in macOS 14.
- The Screen Recording permission (see "For friends" below). Screen Replay runs as a menu-bar app with no Dock icon.
- Window presets see the windows of the current Space only. A window on another Space, or an app in full screen, counts as minimized (or as not found) until you switch to its Space.
- To build from source: the Rust toolchain (stable) installed with `rustup`, the Xcode Command Line Tools (`xcode-select --install`), and the Tauri CLI (`cargo install tauri-cli --version "^2" --locked`; release builds use 2.13.0). Full Xcode is not needed.

## Build and run

Run a development build from the repository root:

```
cargo tauri dev
```

Build the release app and the NSIS installer (on Windows; for macOS see "Build for macOS" below):

```
cargo tauri build
```

The installer is written to `target/release/bundle/nsis/Screen Replay_<version>_x64-setup.exe`.

### Build for macOS

Run a development build the same way (`cargo tauri dev`). To build the release `.app` and `.dmg` for both Apple Silicon and Intel in one universal bundle:

```
rustup target add aarch64-apple-darwin x86_64-apple-darwin
CI=true cargo tauri build --target universal-apple-darwin
```

`CI=true` makes the `.dmg` step skip the Finder window styling (icon layout, background). Without it, macOS asks whether Terminal may control Finder, and the build waits for your answer; if you prefer the styled window, leave `CI=true` out and allow it when asked.

The results are in `target/universal-apple-darwin/release/bundle/` (`macos/Screen Replay.app` and `dmg/Screen Replay_<version>_universal.dmg`). Without `--target`, `cargo tauri build` builds for the current machine only, into `target/release/bundle/`. On macOS the bundle targets, the minimum system version (14.0) and the signing settings come from `app/src-tauri/tauri.macos.conf.json`; Windows bundling is not affected.

**Signing.** macOS ties the Screen Recording permission to the app's code signature. By default the build is signed ad hoc (`-`), which runs fine but changes the signature on every rebuild, so macOS asks for the permission again each time. To keep the permission across your own rebuilds, sign with a stable self-signed certificate. Make it once:

1. Open Keychain Access.
2. Choose Keychain Access → Certificate Assistant → Create a Certificate…
3. Name: `Screen Replay Dev`. Identity Type: Self Signed Root. Certificate Type: Code Signing. Click Create.
4. Check that it is listed in the "login" keychain under "My Certificates".

Then build with the certificate:

```
export APPLE_SIGNING_IDENTITY="Screen Replay Dev"
CI=true cargo tauri build --target universal-apple-darwin
```

The `APPLE_SIGNING_IDENTITY` variable overrides the `-` in `tauri.macos.conf.json`. The app is not notarized (there is no Apple Developer membership), so Gatekeeper warns on the first launch on another Mac; see below.

### For friends (installing on macOS)

1. Open the `.dmg` and drag Screen Replay to Applications.
2. The first launch. The app is not notarized by Apple, so macOS blocks it at first. Use whichever of these suits you:
   - Works on every macOS version, simplest: open Terminal (Applications → Utilities), paste `xattr -cr "/Applications/Screen Replay.app"`, press Return, then open the app normally.
   - macOS 15 (Sequoia) or later, without Terminal: open the app once and dismiss the warning. Then open System Settings → Privacy & Security, scroll down to "Screen Replay was blocked…", click Open Anyway, and confirm with your password or Touch ID. (On macOS 15 right-click → Open no longer works for this.)
   - macOS 14 (Sonoma): right-click (or Control-click) the app in Applications, choose Open, then Open again in the dialog.
3. The app appears as an icon in the menu bar. When it asks for the Screen Recording permission (or shows the banner in its settings window), click "Open System Settings", switch Screen Replay on in Privacy & Security → Screen Recording, and then click "Restart Screen Replay" in the banner. macOS applies a new permission only after the app restarts. After you install an update (a new build), macOS may ask for the Screen Recording permission again.
4. Allow notifications when macOS asks, if you want toasts.

While a preset is bound and the pre-roll is above 0, the app captures the screen all the time to fill the pre-roll, so macOS shows its screen-recording indicator in the menu bar. On macOS 15 and later the system also asks from time to time whether Screen Replay may keep recording. Set the pre-roll to 0 to stop capture while you are not recording.

### Where files go

On Windows, Screen Replay stores its settings in `%APPDATA%\ScreenRecord\settings.json` (the folder name is kept for compatibility) and writes a diagnostic log next to it. Clips go to `%USERPROFILE%\Videos\ScreenRecord` by default.

On macOS the settings and the log are in `~/Library/Application Support/ScreenRecord`, and clips go to `~/Movies/ScreenRecord` by default.

## Tests

```
cargo test --workspace
```

Please also keep `cargo fmt --all` and `cargo clippy --workspace --all-targets` free of warnings. Every pull request and every push to `main` runs fmt, clippy and the tests on Windows and macOS in GitHub Actions (`.github/workflows/ci.yml`). The manual acceptance checklist is in [`docs/acceptance.md`](docs/acceptance.md).

## Releases

Installers are built only for releases. To publish one, set the same `version` in `app/src-tauri/tauri.conf.json` and `app/src-tauri/Cargo.toml`, commit both together with the updated `Cargo.lock`, then push a matching tag:

```
git tag v0.1.0
git push origin v0.1.0
```

`.github/workflows/release.yml` runs the checks and tests again, builds the Windows installer (`*_x64-setup.exe`) and the universal macOS `.dmg` (Apple Silicon and Intel), and publishes both as a GitHub Release. Friends download them from the repository's Releases page. The workflow stops if the tag does not match the version in `tauri.conf.json` and `app/src-tauri/Cargo.toml`. In the file names spaces become dashes, e.g. `Screen-Replay_0.1.0_x64-setup.exe`.

To try the build without publishing, run the workflow by hand (Actions → Release → Run workflow): it builds both installers and keeps them as workflow artifacts. Re-running a tag's workflow replaces the files of the existing release.

## Project layout

| Path | What it holds |
|---|---|
| `crates/core` | `sr-core`: all OS-independent logic (settings, window matching, frames, ring buffer, fragmented MP4 writer, recording state machine, engine, localization). Tested on fakes. |
| `crates/win` | `sr-win`: the Windows implementations (Windows Graphics Capture, Media Foundation encoder, window and monitor enumeration, toasts, sounds, window thumbnails). |
| `crates/mac` | `sr-mac`: the macOS implementations with the same public surface as `sr-win` (ScreenCaptureKit capture, VideoToolbox H.264 encoder, window and display enumeration, notifications, sounds, window thumbnails). |
| `app/src-tauri` | The Tauri 2 application: tray, hotkeys, commands, window management. |
| `app/ui` | The user interface: plain HTML, CSS and JavaScript with no bundler and no external assets. |
| `locales` | UI strings: `en.json` (the source of truth) and `ru.json`. |
| `docs` | Design specs, implementation plans and the acceptance checklist. |

## Adding a language

UI texts live in flat `key → text` JSON files in `locales/`, with `{name}` placeholders. English is the source of truth.

1. Copy `locales/en.json` to `locales/xx.json` and translate the values. Keep every key and every `{placeholder}` name.
2. In `crates/core/src/i18n.rs`, add a variant to the `Lang` enum, add it to `Lang::ALL`, give it a code in `lang_code`, and add an arm to `map()` that embeds `locales/xx.json` with `include_str!`.
3. In `crates/core/src/settings.rs`, add a variant to the `Language` setting enum and its value to the `lenient_enum!(Language { … })` line.
4. In `app/src-tauri/src/state.rs`, map the new `Language` variant to the new `Lang` in `resolve_lang_with`.
5. In `app/ui/index.html`, add a radio to the Language choice in Settings → General, with `value="xx"` and the language's name written in that language.
6. For "System" to pick the new language, extend the system-language check: `ui_language_is_russian` in `crates/win/src/display.rs` only tells Russian from everything else, so it has to report the new language too, and `resolve_lang_with` has to use it.
7. Run `cargo test --workspace`. The parity tests check every language in `Lang::ALL` against English: a test fails if a locale file is missing a key, has an extra one, or uses different placeholders.

A missing key falls back to English, then to the key itself, so a partial translation never crashes the app.

## Contributing

Contributions are welcome. Open an issue to discuss larger changes first. Before sending a pull request, make sure that `cargo test --workspace`, `cargo fmt --all` and `cargo clippy --workspace --all-targets` pass cleanly, that user-visible text goes through the locale files rather than string literals, and that the Russian and English locale files stay in sync. Design background is in `docs/superpowers/specs`.

## License

License: TBD
