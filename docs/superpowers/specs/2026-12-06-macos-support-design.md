# Screen Replay for macOS — design

Date: 2026-12-06. Status: approved.

## Decisions confirmed with the author

- **Always-on capture is accepted on macOS.** The pre-roll needs a running stream. So whenever a preset is bound and the pre-roll is above 0, macOS shows its screen-recording indicator in the menu bar. On macOS 15 and later, the system also asks from time to time whether the app may keep recording the screen. No special mode for macOS: pre-roll 0 already stops idle capture.
- **Approach 1 stays,** even though the `screencapturekit` crate compiles a bundled Swift package during the build.

## Intent and the why

Screen Replay is a Windows tray recorder with pre-roll and post-roll. The author wants the same app on their Mac, and wants to give it to a few friends. It is a personal project: there is no Apple Developer membership and none is planned for now. The app will not go to the App Store.

The Windows build must keep working exactly as it does today.

## Goals

- One codebase that builds a working app on both Windows and macOS.
- On macOS, the same features as on Windows:
  - window, region and monitor presets;
  - pre-roll and post-roll;
  - global hotkeys;
  - tray with three states;
  - the "REC" pill, kept out of the recording;
  - notifications, with "Saved" showing the file in Finder;
  - start and stop sounds;
  - window picker with previews and icons;
  - automatic rebinding of a window preset when its window appears again;
  - themes, English and Russian, autostart.
- A friend can install a `.dmg`, get past Gatekeeper with a documented step, grant the Screen Recording permission once, and record.
- The Screen Recording permission survives rebuilds of the author's own builds.

## Non-goals

- App Store distribution, notarization, or a paid Developer ID.
- Audio recording (Windows does not record audio either).
- Linux.
- Changing settings, file formats or the recording logic in `sr-core`, beyond what the new platform needs.

## Anti-goals (a failure even if macOS works)

- Any change in behaviour or text on Windows, beyond renaming internal modules.
- `cargo test --workspace` stops passing on Windows, or stops building on macOS.
- Platform `#[cfg]` scattered through the app logic, rather than kept at the platform edge.

## Constraints

- The development machine has the Command Line Tools only, not Xcode. Everything must build with `cargo` and the macOS SDK from the Command Line Tools.
- Minimum macOS version: **14 (Sonoma)**. The window picker previews need `SCScreenshotManager`, which arrived in macOS 14, and `CGWindowListCreateImage` is obsolete. macOS 14 runs on Macs from about 2018 onward, which is enough for a handful of friends.
- The app is a universal binary: Apple Silicon and Intel.
- macOS requires the Screen Recording permission, both for capture and for reading other windows' titles. Without it the app must explain what to do, not just fail.
- Without a stable code signature, macOS forgets the permission on every rebuild.

## Approaches considered

1. **Chosen: the `screencapturekit` crate for capture, `objc2-*` bindings for everything else.** Capture is the hardest part, and the crate already handles it: content filters, excluding our own windows, the cursor, the window going away. It is actively maintained: version 12.0.1 was published on 2026-12-02. Its `build.rs` compiles a small bundled Swift package with SwiftPM, so `swiftc` runs during the build. We write no Swift ourselves. Swift 6.2 and SwiftPM come with the Command Line Tools, and the build script builds per architecture, so a universal build works. VideoToolbox, CoreGraphics, AppKit and UserNotifications are called through the `objc2` family (0.3.x). The style stays close to `sr-win`, which also uses a capture crate (`windows-capture`) plus raw bindings. The cost is a dependency on a third-party crate.
2. **Everything by hand on `objc2`, including ScreenCaptureKit.** This gives full control and fewer dependencies. The cost is about twice the `unsafe` code, mostly delegate and dispatch-queue plumbing for the stream.
3. **The macOS layer in Swift, bridged with `swift-bridge`.** This is the most native code. The cost is a second language and the Swift toolchain in the build, which is too much for a one-person project.

The author picked approach 1.

## Design

### Workspace layout

- `crates/core` (`sr-core`): unchanged, apart from the permission error and notice (see "Screen Recording permission"), the default hotkeys per platform, and the i18n platform overrides.
- `crates/win` (`sr-win`): unchanged code. `lib.rs` gets `#![cfg(windows)]`, so the crate is empty on other systems and `cargo test --workspace` builds on macOS.
- `crates/mac` (`sr-mac`): new. It gets `#![cfg(target_os = "macos")]` and the same public surface as `sr-win`, so the app sees one shape.
- `app/src-tauri`:
  - `sr-win` and `windows` become `[target.'cfg(windows)'.dependencies]`.
  - `sr-mac` becomes `[target.'cfg(target_os = "macos")'.dependencies]`.
  - A new module `platform.rs` is the only place in the app with OS `#[cfg]`s. It re-exports the platform types and functions under neutral names: `Capture`, `WindowSystemImpl`, `create_encoder`, `watch_windows`, `WatchHandle`, `Notifier`, `play`, `Sound`, `window_thumbnail`, `reveal_file`, `open_folder`, `device_of_window`, `work_area_of_device`, `primary_work_area`, `scale_of_device`, `exclude_from_capture`, `show_inactive`, `system_language_is_russian`.
  - `main.rs`, `commands.rs`, `indicator.rs`, `state.rs` and `tray.rs` use `crate::platform::*` instead of `sr_win::*` and Win32 calls.

### What `sr-mac` implements

| Need | Windows today | macOS |
|---|---|---|
| Capture (`CaptureSource`) | WGC via `windows-capture` | `SCStream` via `screencapturekit`. BGRA output; `minimumFrameInterval` set from the fps cap; `showsCursor` from the preset. Monitor and region capture the whole display at pixel size (points × scale), and the engine crops, as on Windows. The filter excludes this app's own windows, so the pill never ends up in a clip. A stopped stream or a closed window sends `CaptureEvent::Closed`. |
| Encoder (`VideoEncoder`) | Media Foundation | `VTCompressionSession`, H.264 High with Main as fallback. Real-time, frame reordering off (no B-frames), average bitrate with a data-rate limit, keyframe interval from the params. `request_keyframe` sets `kVTEncodeFrameOptionKey_ForceKeyFrame`. Input is the core's `Nv12Frame`, copied into an NV12 `CVPixelBuffer` from a pool. The output is already AVCC; SPS and PPS come from the format description of the first keyframe. The callback output is collected in a queue that `encode` drains. A software fallback is used when hardware is unavailable, the same idea as `HW_FAILED`. |
| Windows and monitors (`WindowSystem`) | `EnumWindows` and friends | `CGWindowListCopyWindowInfo`: on-screen, layer 0, not our process, with a non-empty title. `WindowId` = `CGWindowID`. `exe_name` = the owning app's executable name from `NSRunningApplication`. Monitors come from `CGGetActiveDisplayList`, in pixels. |
| Monitor identity (`device_name`) | GDI name `\\.\DISPLAY1` | The display UUID (`CGDisplayCreateUUIDFromDisplayID`), which stays stable across reboots and re-plugging. The UI shows a short label instead of the raw UUID. |
| Window watcher (auto-rebind) | WinEvent hooks | A background thread that polls the window list once a second and calls `on_change` when the set of (id, title) changes. Dropping the handle stops it. |
| Thumbnails | `PrintWindow` + icon | `SCScreenshotManager` fitted into 320×200, plus the owning app's icon at 32×32 from `NSRunningApplication.icon`. Both are PNG; the output struct is the same. |
| Notifications | WinRT toasts | `UNUserNotificationCenter`. Clicking "Saved" reveals the file in Finder. Authorization is requested on first use. In unbundled dev builds this API is unavailable: a warning is logged and the notification is skipped. |
| Reveal or open a folder | `explorer.exe` | `open -R <file>` and `open <dir>` |
| Sounds | `PlaySoundW` | `NSSound` built from the same embedded WAV files (moved to a shared place, or included by both crates). |
| Pill shown without taking focus | `SetWindowPos(HWND_TOPMOST, SWP_NOACTIVATE)` | `orderFrontRegardless` on the `NSWindow`, with a floating window level, `canJoinAllSpaces` and full-screen auxiliary behaviour. The app never activates. |
| Pill kept out of the recording | `WDA_EXCLUDEFROMCAPTURE` | The capture filter excludes the app, plus `NSWindow.sharingType = none` for other recorders where the OS still honours it. |
| Work area and scale | `rcWork`, `GetDpiForMonitor` | `NSScreen.visibleFrame` converted to top-left pixel coordinates, and `backingScaleFactor`. |
| System language | `GetUserDefaultUILanguage` | The first entry of `NSLocale.preferredLanguages` starts with `ru`. |

### App behaviour on macOS

- **Tray app:** activation policy `Accessory`, so there is no Dock icon. Showing the settings window activates the app.
- **Paths:** the settings and log go to `~/Library/Application Support/ScreenRecord/`. This already works through `dirs::config_dir()`; the `APPDATA` override stays as is. Clips default to `~/Movies/ScreenRecord` through `dirs::video_dir()`. Neither needs a change.
- **Default hotkeys on macOS:** `Cmd+Shift+F9`, `Cmd+Shift+F10` and `Cmd+Shift+F11`. On Windows they stay `Ctrl+Shift+…`. *(My call: the same keys with the platform's main modifier. On MacBooks the F-keys need Fn unless the system setting says otherwise.)* The default is chosen in `Settings::default()` by `cfg`, so existing settings files are untouched.
- **Hotkey editor:** the UI already records `Super` for the Command key. On macOS it is displayed as `Cmd`, and `Alt` as `Option`.
- **Screen Recording permission.** The engine starts capture as soon as a preset is bound, to fill the pre-roll, not on the Start hotkey. So a missing permission shows up when the pipeline starts. *(My call, below.)*
  - At startup the app checks `CGPreflightScreenCaptureAccess`. If access is missing, it calls `CGRequestScreenCaptureAccess` once, which shows the system prompt.
  - `sr-core` gets two small additions:
    - a marker error type `platform::PermissionDenied`;
    - a `Notice::CapturePermissionNeeded` variant.
  - When `CaptureSource::start` fails with an error that downcasts to `PermissionDenied`, the engine raises that notice once per binding, instead of only logging. It then loses the target as it does today. Only `sr-mac` ever returns this error, so Windows behaviour does not change. Engine tests use a fake that returns it.
  - Retrying stays as it is today. The engine re-binds on window changes and on a settings change.
  - Without the permission, macOS hides other windows' titles, so window presets read as "not found". The banner below explains why.
  - The settings window shows a banner while preflight fails. It has a button that opens System Settings → Privacy & Security → Screen Recording (`x-apple.systempreferences:` URL) and a "Restart Screen Replay" button. macOS applies a newly granted permission only after the app restarts.
  - New locale keys are added in English and Russian.
- **Autostart:** `tauri-plugin-autostart` with `MacosLauncher::LaunchAgent`, which is already configured.

### Texts that name Windows

Some strings name Windows or Explorer: "Start with Windows", "File Explorer", "Windows notifications", "follows Windows", "Windows doesn't accept this hotkey", and Alt+Tab in the docs.

Platform overrides are added to i18n. On macOS, the lookup first tries `<key>@macos` and falls back to `<key>`. Only the keys that differ get a `@macos` variant, in both locale files. Windows text does not change at all.

The parity tests are extended: an `@macos` key must have a base key, and the same placeholders.

### Bundling and signing

- `tauri.conf.json`:
  - Bundle targets per platform: NSIS on Windows; `app` and `dmg` on macOS.
  - `bundle.macOS.minimumSystemVersion = "14.0"`.
  - An `Info.plist` fragment with `LSUIElement = true` and `NSScreenCaptureUsageDescription`.
  - `signingIdentity` read from an environment variable, so Windows and CI are not affected.
- A self-signed code-signing certificate, "Screen Replay Dev", made once in Keychain Access. The README gets step-by-step instructions. Builds are signed with it, which keeps the permission across rebuilds. With no certificate, the build is signed ad hoc (`-`) and still runs.
- Universal build: `cargo tauri build --target universal-apple-darwin`. This needs `rustup target add x86_64-apple-darwin aarch64-apple-darwin`; the README says so.
- The README gets a "For friends" section:
  - open the `.dmg` and drag the app to Applications;
  - the first launch is right-click → Open, or `xattr -cr "/Applications/Screen Replay.app"`;
  - grant Screen Recording and restart the app.

### Testing

- `sr-core` tests stay platform-free and run on both systems.
- `sr-mac` gets tests in the style of `crates/win/tests`:
  - listing displays and windows;
  - encoding synthetic NV12 frames into valid AVCC with SPS and PPS;
  - a short capture of the main display, `#[ignore]` because it needs the permission;
  - a thumbnail.
- Windows safety:
  - `cargo check --workspace --target x86_64-pc-windows-msvc` on the Mac, if the toolchain allows it (Tauri's build script may need Windows tools; if it does, check `sr-win` and `sr-core` only);
  - the author runs `cargo test --workspace` and the acceptance checklist on Windows before merging.
- `docs/acceptance.md` gets a macOS section that mirrors the Windows checks, plus the permission flow.

### Order of work

1. Workspace and app split: `cfg` gates, `platform.rs`, target-specific dependencies. Windows must build unchanged.
2. `sr-mac`: windows and monitors, capture, encoder. Recording works end to end.
3. Pill, notifications, sounds, reveal in Finder, permission flow.
4. Thumbnails, window watcher, texts, hotkey display, bundling and README.

## Left to the builder

- Exact `screencapturekit` 12.x API usage, and which `objc2-*` features to enable.
- How the VideoToolbox callback hands samples to `encode` (channel or mutex queue), and the software-fallback detail.
- Whether the WAV assets move to a shared folder or are included from `crates/win/assets` by path.
- The short monitor label shown instead of the display UUID: "Built-in" or the screen's localized name from `NSScreen.localizedName`.
- Whether `cargo check` for the Windows target works from macOS; if it does not, a scripted note in the README.
