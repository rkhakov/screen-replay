# Development

[Back to README](../README.md)

## Tests

```
cargo test --workspace
```

Please also keep `cargo fmt --all` and `cargo clippy --workspace --all-targets` free of warnings. Every pull request and every push to `main` runs fmt, clippy and the tests on Windows and macOS in GitHub Actions (`.github/workflows/ci.yml`).

## Project layout

| Path | What it holds |
|---|---|
| `crates/core` | `sr-core`: all OS-independent logic (settings, window matching, frames, ring buffer, fragmented MP4 writer, recording state machine, engine, localization). Tested on fakes. |
| `crates/win` | `sr-win`: the Windows implementations (Windows Graphics Capture, Media Foundation encoder, window and monitor enumeration, toasts, sounds, window thumbnails). |
| `crates/mac` | `sr-mac`: the macOS implementations with the same public surface as `sr-win` (ScreenCaptureKit capture, VideoToolbox H.264 encoder, window and display enumeration, notifications, sounds, window thumbnails). |
| `app/src-tauri` | The Tauri 2 application: tray, hotkeys, commands, window management. |
| `app/ui` | The user interface: plain HTML, CSS and JavaScript with no bundler and no external assets. |
| `app/ui-mock` | A stand-in for the Rust side, to run the settings page in a browser (see below). Not part of the app. |
| `locales` | UI strings: `en.json` (the source of truth) and `ru.json`. |

## The settings page in a browser

`app/ui-mock` runs the real settings page from `app/ui` in a browser, without the app. `mock.js` stands in for `window.__TAURI__`: it answers every command the page invokes with sample data (presets from `settings.json`, three monitors, four windows, fake snapshots) and delivers the events. Use it to check layout and behaviour without taking over the screen. It runs no Rust and no OS code, so check captures, permissions and real windows in the app.

Serve the repository root and open the page:

```bash
python3 -m http.server 8765 --bind 127.0.0.1
```

Then open <http://127.0.0.1:8765/app/ui-mock/>. URL parameters: `lang=en|ru` is the language for the "System" setting, and `os=windows|macos` picks the texts (`macos`, the default, uses the `<key>@macos` overrides).

In the browser console, `mock.setRecording(true)` locks the page as a recording does, `mock.emit(name, payload)` sends any event, and `mock.calls` lists the commands invoked so far. A command the mock does not know fails with `mock: no command …`: add it to `commands` in `mock.js` when the page starts using a new one. The test `ui_mock_settings_match_the_struct` in `crates/core/src/settings.rs` fails when `settings.json` no longer matches the `Settings` fields.

## Adding a language

UI texts live in flat `key → text` JSON files in `locales/`, with `{name}` placeholders. English is the source of truth.

1. Copy `locales/en.json` to `locales/xx.json` and translate the values. Keep every key and every `{placeholder}` name.
2. In `crates/core/src/i18n.rs`, add a variant to the `Lang` enum, add it to `Lang::ALL`, give it a code in `lang_code`, and add an arm to `map()` that embeds `locales/xx.json` with `include_str!`.
3. In `crates/core/src/settings.rs`, add a variant to the `Language` setting enum and its value to the `lenient_enum!(Language { … })` line.
4. In `app/src-tauri/src/state.rs`, map the new `Language` variant to the new `Lang` in `resolve_lang_with`.
5. In `app/ui/index.html`, add a radio to the Language choice in Settings → General, with `value="xx"` and the language's name written in that language.
6. For "System" to pick the new language, extend the system-language check on both platforms: `ui_language_is_russian` in `crates/win/src/display.rs` and in `crates/mac/src/display.rs` only tells Russian from everything else. Both have to report the new language too, as do their `system_language_is_russian` wrappers in `app/src-tauri/src/platform.rs` (one per platform), and `resolve_lang_with` has to use it.
7. Run `cargo test --workspace`. The parity tests check every language in `Lang::ALL` against English: a test fails if a locale file is missing a key, has an extra one, or uses different placeholders.

A missing key falls back to English, then to the key itself, so a partial translation never crashes the app.
