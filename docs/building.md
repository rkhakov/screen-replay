# Build from source

[Back to README](../README.md)

## Requirements

**Windows**

- The Rust toolchain (stable, MSVC) with the Visual Studio C++ build tools, and the Tauri CLI (`cargo install tauri-cli --version "^2" --locked`; release builds use 2.13.0).

**macOS**

- The Rust toolchain (stable) installed with `rustup`, the Xcode Command Line Tools (`xcode-select --install`), and the Tauri CLI (`cargo install tauri-cli --version "^2" --locked`; release builds use 2.13.0). Full Xcode is not needed.

## Build

Run a development build from the repository root:

```
cargo tauri dev
```

Build the release app and the NSIS installer (on Windows; for macOS see [Build for macOS](#build-for-macos)):

```
cargo tauri build
```

The installer is written to `target/release/bundle/nsis/Screen Replay_<version>_x64-setup.exe`.

## Build for macOS

Run a development build the same way (`cargo tauri dev`). To build the release `.app` and `.dmg` for both Apple Silicon and Intel in one universal bundle:

```
rustup target add aarch64-apple-darwin x86_64-apple-darwin
CI=true cargo tauri build --target universal-apple-darwin
```

`CI=true` makes the `.dmg` step skip the Finder window styling (icon layout, background). Without it, macOS asks whether Terminal may control Finder, and the build waits for your answer; if you prefer the styled window, leave `CI=true` out and allow it when asked.

The results are in `target/universal-apple-darwin/release/bundle/` (`macos/Screen Replay.app` and `dmg/Screen Replay_<version>_universal.dmg`). Without `--target`, `cargo tauri build` builds for the current machine only, into `target/release/bundle/`. On macOS the bundle targets, the minimum system version (14.0) and the signing settings come from `app/src-tauri/tauri.macos.conf.json`; Windows bundling is not affected.

### Signing

macOS ties the Screen Recording permission to the app's code signature. By default the build is signed ad hoc (`-`), which runs fine but changes the signature on every rebuild, so macOS asks for the permission again each time. To keep the permission across your own rebuilds, sign with a stable self-signed certificate. Make it once:

1. Open Keychain Access.
2. Choose Keychain Access → Certificate Assistant → Create a Certificate…
3. Name: `Screen Replay Dev`. Identity Type: Self Signed Root. Certificate Type: Code Signing. Click Create.
4. Check that it is listed in the "login" keychain under "My Certificates".

Then build with the certificate:

```
export APPLE_SIGNING_IDENTITY="Screen Replay Dev"
CI=true cargo tauri build --target universal-apple-darwin
```

The `APPLE_SIGNING_IDENTITY` variable overrides the `-` in `tauri.macos.conf.json`. The app is not notarized, so Gatekeeper warns on the first launch on another Mac; see [Install](install.md#install).
