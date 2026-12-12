# Screen Replay

Screen Replay is a screen recorder for Windows and macOS that remembers what just happened. It keeps a rolling pre-roll buffer in memory, so when you press the "Start recording" hotkey the clip begins N seconds *before* the press. After "Stop recording" it keeps recording for M more seconds (the post-roll tail), so the moment you wanted is not lost.

It is a small tray app built with Rust and Tauri 2. Clips are saved as MP4 (H.264, no audio).

## Features

- Presets for a single window, a screen region or a whole monitor
- Pre-roll and post-roll of up to 300 s each
- Configurable global hotkeys to start, stop and switch presets
- On-screen recording indicator that never appears in your clips, plus optional notifications and sounds
- Crash-tolerant MP4 files
- Light and dark themes; English and Russian interface

Default hotkeys (`Cmd` instead of `Ctrl` on macOS): `Ctrl+Shift+F9` start, `Ctrl+Shift+F10` stop, `Ctrl+Shift+F11` next preset.

See [Features and behaviour](docs/usage.md) for the details, including where clips, settings and logs are stored.

## Install

Requires Windows 10 (version 2004 or later), Windows 11, or macOS 14 or later (Apple Silicon or Intel).

Download the latest installer from the [Releases page](https://github.com/rkhakov/screen-replay/releases).

- **Windows:** run `Screen-Replay_<version>_x64-setup.exe`. The installer is not code-signed; if SmartScreen warns, click More info → Run anyway.
- **macOS:** open `Screen-Replay_<version>_universal.dmg` and drag Screen Replay to Applications. The app is not notarized, so macOS blocks the first launch: run `xattr -cr "/Applications/Screen Replay.app"` in Terminal, then open the app. Grant the Screen Recording permission when asked and restart the app.

See [Installation](docs/install.md) for other ways past the first-launch block and for macOS permissions. If you have version 0.1.0, read [Upgrading from 0.1.0](docs/install.md#upgrading-from-010) first.

## Build from source

With the Rust toolchain and the Tauri CLI installed, run a development build from the repository root:

```
cargo tauri dev
```

Build the release app and the installer on Windows:

```
cargo tauri build
```

On macOS:

```
CI=true cargo tauri build
```

See [Build from source](docs/building.md) for prerequisites, the universal macOS build and signing.

## Documentation

- [Features and behaviour](docs/usage.md)
- [Installation](docs/install.md)
- [Build from source](docs/building.md)
- [Development](docs/development.md): tests, project layout, adding a language
- [Releases](docs/releasing.md): publishing a new version

## Contributing

Contributions are welcome. Open an issue to discuss larger changes first. Before sending a pull request, make sure that `cargo test --workspace`, `cargo fmt --all` and `cargo clippy --workspace --all-targets` pass cleanly, that user-visible text goes through the locale files rather than string literals, and that the Russian and English locale files stay in sync.

## License

License: TBD
