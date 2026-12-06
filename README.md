# Screen Replay

Screen Replay is a screen recorder for Windows that remembers what just happened. It keeps a rolling pre-roll buffer in memory, so when you press the "Start recording" hotkey the clip begins N seconds *before* the press. After "Stop recording" it keeps recording for M more seconds (the post-roll tail), so the moment you wanted is not lost.

It is a small tray app built with Rust and Tauri 2. Clips are saved as MP4 (H.264, no audio).

## Features

- **Three kinds of target, saved as presets:** a single window, a screen region, or a whole monitor. Exactly one preset is active. Screen Replay never guesses: if a window preset matches no window, or more than one, it tells you and records nothing.
- **Pre-roll and post-roll:** up to 300 s each, shared by all presets. Set either to 0 to turn it off; with a pre-roll of 0 nothing is captured while you are not recording.
- **Global hotkeys:** start, stop and switch to the next preset (defaults `Ctrl+Shift+F9`, `Ctrl+Shift+F10` and `Ctrl+Shift+F11`), all configurable.
- **Recording indicators:** a small on-screen pill shows "REC", the post-roll countdown and "Saved". The pill is excluded from screen capture, so it never ends up in your clips. Optional toast notifications (started, stopping, saved) and optional start/stop sounds.
- **Tray icon with three states:** idle, recording, and finishing the tail. The tray menu switches presets and starts or stops recording.
- **Window picker with previews:** when you create a window preset, open windows are shown as a grid of snapshot cards, like Alt+Tab.
- **Themes:** System, Light or Dark, switched live.
- **Languages:** English and Russian, selectable in Settings → General (System, English, Русский). A change applies at once, without a restart.
- **Crash-tolerant files:** clips are written as fragmented MP4, so a crash or power loss leaves a playable file that lacks at most the last second or two.
- Settings changes are saved automatically. Autostart with Windows is available and off by default.

Screen Replay does not record audio.

## Requirements

- Windows 10 (version 2004 or later) or Windows 11. Windows Graphics Capture is required; the recording pill relies on a capture-exclusion flag that Windows 10 supports from version 2004.
- To build from source: the Rust toolchain (stable, MSVC) with the Visual Studio C++ build tools, and the Tauri CLI (`cargo install tauri-cli --version "^2" --locked`).

## Build and run

Run a development build from the repository root:

```
cargo tauri dev
```

Build the release app and the NSIS installer:

```
cargo tauri build
```

The installer is written to `target/release/bundle/nsis/Screen Replay_<version>_x64-setup.exe`.

Screen Replay stores its settings in `%APPDATA%\ScreenRecord\settings.json` (the folder name is kept for compatibility) and writes a diagnostic log next to it. Clips go to `%USERPROFILE%\Videos\ScreenRecord` by default.

## Tests

```
cargo test --workspace
```

Please also keep `cargo fmt --all` and `cargo clippy --workspace --all-targets` free of warnings. The manual acceptance checklist is in [`docs/acceptance.md`](docs/acceptance.md).

## Project layout

| Path | What it holds |
|---|---|
| `crates/core` | `sr-core`: all OS-independent logic (settings, window matching, frames, ring buffer, fragmented MP4 writer, recording state machine, engine, localization). Tested on fakes. |
| `crates/win` | `sr-win`: the Windows implementations (Windows Graphics Capture, Media Foundation encoder, window and monitor enumeration, toasts, sounds, window thumbnails). |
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
