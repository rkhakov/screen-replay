# macOS Support Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build and run Screen Replay on macOS 14+ with the same features as on Windows, while the Windows build stays unchanged.

**Architecture:** A new crate, `crates/mac` (`sr-mac`), implements the `sr-core` platform traits with ScreenCaptureKit (through the `screencapturekit` crate), VideoToolbox, CoreGraphics and AppKit (through `objc2-*`). `sr-win` and `sr-mac` are gated to their OS. The Tauri app reaches the OS only through one module, `app/src-tauri/src/platform.rs`, which holds the `cfg`s.

**Tech Stack:**
- Rust 2021, Tauri 2;
- `screencapturekit` 12.x;
- `objc2` 0.6 with `objc2-foundation`, `objc2-app-kit`, `objc2-core-graphics`, `objc2-core-media`, `objc2-core-video`, `objc2-video-toolbox` and `objc2-user-notifications`, all 0.3.x;
- `block2`.

**Spec:** `docs/superpowers/specs/2026-12-06-macos-support-design.md`

## Global Constraints

- Minimum macOS: `14.0`. The bundle is universal (`universal-apple-darwin`).
- Windows behaviour and Windows texts must not change. Code inside `crates/win/src` is not edited, except for `lib.rs`, which gets `#![cfg(windows)]`.
- OS `#[cfg]`s in the app live only in `app/src-tauri/src/platform.rs`. One exception: `.set_activation_policy` in `main.rs`, gated with `#[cfg(target_os = "macos")]`.
- Every user-visible text goes through `locales/en.json` and `locales/ru.json`. A macOS-only wording is a `<key>@macos` entry, present in both files.
- Default hotkeys on macOS: `Cmd+Shift+F9`, `Cmd+Shift+F10` and `Cmd+Shift+F11`. Windows keeps `Ctrl+Shift+F9`, `Ctrl+Shift+F10` and `Ctrl+Shift+F11`.
- Monitor `device_name` on macOS is the display UUID string from `CGDisplayCreateUUIDFromDisplayID`.
- `WindowId` on macOS is a `CGWindowID` widened to `isize`.
- The `sr-mac` public API mirrors `sr-win`. The names are fixed in Task 4.
- The definition of done is per OS:
  - On macOS: `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` all pass.
  - On Windows: nothing new is required here; the author checks it.

## Review Focus

1. **A missing Screen Recording permission.** Capture start fails → exactly one "permission needed" notice, no crash, and the banner is shown in settings. Covered by Task 1 (engine test) and Task 8 (banner).
2. **A display unplugged while a Monitor preset is bound.** The stream stops → `CaptureEvent::Closed` → the existing `MonitorUnavailable` path. Covered by the Task 5 test `stream_stop_sends_closed` (sink receives `Closed` when stop is triggered by the delegate error path).
3. **Retina scaling.** Monitor sizes and region rects are physical pixels: `width = points × backingScaleFactor`. A region picked on a 2× display crops the right area. Covered by Task 4 `monitors_are_in_pixels` (`width` equals `CGDisplayPixelsWide`).
4. **Odd or huge window sizes.** The encoder gets `output_size()`-normalized even dimensions; VideoToolbox must accept 64×64 up to 4096×2304. Covered by Task 6 `encodes_min_and_max_sizes`.
5. **The pill showing up in the clip.** The app's own windows are excluded by the content filter. Covered by Task 5 `filter_excludes_own_app` (unit test on the filter builder: own PID is in the excluded apps list).

---

### Task 1: Permission-denied error and notice in `sr-core`

**Files:**
- Modify: `crates/core/src/platform.rs` (add the error type)
- Modify: `crates/core/src/notices.rs` (new variant)
- Modify: `crates/core/src/engine.rs:323-345` (`start_pipeline`)
- Modify: `crates/core/src/fakes.rs` (`FakeCaptureState.deny_permission`)
- Modify: `locales/en.json`, `locales/ru.json`
- Test: `crates/core/tests/engine.rs`

**Interfaces:**
- Produces:
  - `sr_core::platform::PermissionDenied`: `#[derive(Debug)] pub struct PermissionDenied;`, implementing `Display` ("screen recording permission denied") and `std::error::Error`. Re-export it from the `sr_core` root, like the other platform types.
  - `Notice::CapturePermissionNeeded`, which maps to key `notice.capture_permission_needed`. `is_error()` is true for it.
  - `FakeCaptureState { deny_permission: bool, .. }`: while it is set, `start` returns `Err(anyhow::Error::new(PermissionDenied))` without marking `running`.

- [ ] **Step 1: Write the failing tests** in `crates/core/tests/engine.rs`, using the existing `H` harness.
  - `permission_denied_notifies_once`:
    - set `cap.deny_permission = true`;
    - bind a monitor preset and send `Command::WindowsChanged` twice;
    - assert that `notes.all()` contains `Notice::CapturePermissionNeeded` exactly once and that `cap.running == false`.
  - `permission_notice_again_after_success`:
    - deny, then bind → 1 notice;
    - allow and re-bind (settings change) → capture running;
    - deny again and re-bind → 2 notices in total.

- [ ] **Step 2: Run** `cargo test -p sr-core --test engine permission`. Expected: FAIL to compile (`deny_permission` and the new notice do not exist).

- [ ] **Step 3: Implement.**
  - In `start_pipeline`'s `Err(e)` arm, if `e.chain().any(|c| c.is::<PermissionDenied>())` and the new field `permission_notified: bool` is false, notify and set the field.
  - Reset `permission_notified` to false on `Ok`.
  - Keep the `log::warn!` and `self.lose_target()` as they are.
  - Add the locale keys:
    - en: `"notice.capture_permission_needed": "Screen Replay needs the Screen Recording permission. Open Settings to grant it."`
    - ru: `"notice.capture_permission_needed": "Screen Replay нужно разрешение «Запись экрана». Откройте настройки, чтобы его выдать."`

- [ ] **Step 4: Run** `cargo test -p sr-core`. Expected: all PASS, including the locale parity tests.

- [ ] **Step 5: Commit** `feat(core): permission-denied capture error and notice`

### Task 2: Platform overrides in i18n (`<key>@macos`)

**Files:**
- Modify: `crates/core/src/i18n.rs`
- Modify: `locales/en.json`, `locales/ru.json`
- Test: `crates/core/src/i18n.rs` (tests module)

**Interfaces:**
- Produces:
  - `pub const PLATFORM_SUFFIX: Option<&str>`: `Some("@macos")` under `cfg(target_os = "macos")`, else `None`.
  - Private `fn resolve_for(cur: &Map, en: &Map, key: &str, suffix: Option<&str>) -> String`. It tries `key+suffix` in `cur`, then `key+suffix` in `en`, then `key` in `cur`, then `key` in `en`, then the key itself.
  - `strings(lang)` returns base keys only. On macOS each base value is replaced by its `@macos` value, resolved the same way. No `@macos` keys are ever returned.

- [ ] **Step 1: Write failing tests:**
  - `override_wins_when_suffix_given`: maps `{a: "A", a@macos: "M"}` → `resolve_for(.., "a", Some("@macos")) == "M"` and `resolve_for(.., "a", None) == "A"`.
  - `override_falls_back_to_en_override_before_cur_base`: cur `{a: "Ра"}`, en `{a: "A", a@macos: "M"}`, suffix `Some` → `"M"`.
  - `every_override_has_a_base_key_and_same_placeholders`: for each lang in `Lang::ALL`, every key ending in `@macos` has its base key in `en.json`, with the same placeholder set.
  - `strings_never_expose_suffixed_keys`.
- [ ] **Step 2: Run** `cargo test -p sr-core i18n`. Expected: FAIL.
- [ ] **Step 3: Implement.** `tr` calls `resolve_for(.., PLATFORM_SUFFIX)`. Add the `@macos` entries in both files, translated in the same style:
  - `error.open_explorer@macos` → "Couldn't open Finder: {error}";
  - `ui.general.autostart@macos` → "Open at login";
  - `ui.general.autostart_hint@macos` → "Start Screen Replay when you log in";
  - `ui.general.language_hint@macos` → "System uses the macOS language";
  - `ui.general.theme_hint@macos` → "System follows macOS";
  - `ui.hk.invalid@macos` → "macOS doesn't accept this hotkey — choose another";
  - `ui.ind.notifications@macos` → "macOS notifications";
  - `ui.ind.notify_saved_hint@macos` → "Click the notification to show the file in Finder";
  - also every other key in `en.json` whose value contains "Windows", "Explorer" or "Alt+Tab" (grep for them).
- [ ] **Step 4: Run** `cargo test --workspace` on macOS. Expected: PASS, including the app's `every_key_used_exists_in_en_json`.
- [ ] **Step 5: Commit** `feat(i18n): per-platform text overrides`

### Task 3: Per-platform default hotkeys

**Files:** Modify `crates/core/src/settings.rs:41-60` and its test `defaults_match_spec` (~line 317).

- [ ] **Step 1:** Change the test to expect `format!("{MOD}+Shift+F9")` and so on, where test-local `const MOD: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };`. Run it; it FAILS on macOS.
- [ ] **Step 2:** In `Default for Hotkeys`, use the same `cfg!` choice. First check that `tauri-plugin-global-shortcut` parses `"Cmd"`. If it does not, use `"Super"`, and change the test and the Global Constraints line to match.
- [ ] **Step 3:** `cargo test -p sr-core settings` PASS. **Commit** `feat(settings): Cmd-based default hotkeys on macOS`

### Task 4: Workspace split, `sr-mac` skeleton with windows/monitors/display, app `platform.rs`

This is the largest wiring task. It ends with the app compiling and starting on macOS. Capture is a stub here; Tasks 5 and 6 replace it.

**Files:**
- Modify: `crates/win/src/lib.rs` (add `#![cfg(windows)]` as the first line); `crates/win/Cargo.toml` (move every dependency under `[target.'cfg(windows)'.dependencies]`, and likewise the dev-dependencies the tests need)
- Create: `crates/mac/Cargo.toml`, `crates/mac/src/lib.rs` (`#![cfg(target_os = "macos")]`), `crates/mac/src/windows_list.rs`, `crates/mac/src/display.rs`, `crates/mac/src/shell.rs`, `crates/mac/src/sound.rs`, `crates/mac/src/permission.rs`
- Modify: root `Cargo.toml` (members += `crates/mac`)
- Modify: `app/src-tauri/Cargo.toml`: `sr-win` and `windows` under `[target.'cfg(windows)'.dependencies]`; `sr-mac` and `objc2-app-kit` (for the pill window) under `[target.'cfg(target_os = "macos")'.dependencies]`
- Create: `app/src-tauri/src/platform.rs`
- Modify: `app/src-tauri/src/{main,commands,indicator,state,tray}.rs` to call `crate::platform::*` only

**Interfaces:**
- Produces (`sr-mac` public API; Tasks 5–9 add the rest):
  - `pub struct MacWindowSystem;` implements `WindowSystem`:
    - `list_windows`: `CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | ExcludeDesktopElements)`, layer 0, owner PID ≠ own PID, non-empty `kCGWindowName`; `exe_name` = `NSRunningApplication(pid).executableURL.lastPathComponent`;
    - `is_alive(id)`: the id is in the list with `kCGWindowListOptionIncludingWindow`;
    - `is_minimized(id)`: alive but not `kCGWindowIsOnscreen`;
    - `monitors`: `CGGetActiveDisplayList`, with `width`/`height` = `CGDisplayPixelsWide`/`High` and `x`/`y` = `CGDisplayBounds.origin × scale`.
  - `display.rs`:
    - `pub fn device_of_window(id: WindowId) -> Option<String>`: the display containing the window bounds' centre;
    - `pub fn work_area_of_device(uuid: &str) -> Option<Rect>`: the `NSScreen` whose `NSScreenNumber` maps to the UUID; `visibleFrame` flipped to top-left (`y = primaryHeight − (vf.y + vf.h)`), × `backingScaleFactor`;
    - `pub fn primary_work_area() -> Rect`;
    - `pub fn scale_of_device(uuid: &str) -> f64`;
    - `pub fn monitor_label(uuid: &str) -> Option<String>`: `NSScreen.localizedName`;
    - `pub fn ui_language_is_russian() -> bool`: the first `NSLocale.preferredLanguages` entry starts with `"ru"`.
  - `shell.rs`: `pub fn reveal_file(p: &Path) -> io::Result<()>` (`open -R`), `pub fn open_folder(p: &Path) -> io::Result<()>` (`open`), `pub fn open_privacy_settings() -> io::Result<()>` (`open "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"`).
  - `sound.rs`: `pub enum Sound { Start, Stop }` and `pub fn play(Sound)`: `NSSound::initWithData` over `include_bytes!("../../win/assets/start.wav")` and `stop.wav`.
  - `permission.rs`: `pub fn screen_capture_allowed() -> bool` (`CGPreflightScreenCaptureAccess`) and `pub fn request_screen_capture()` (`CGRequestScreenCaptureAccess`).
- Produces (app `platform.rs`, the same names on both OSes):
  - `pub type WindowSystemImpl` (`WinWindowSystem` / `MacWindowSystem`);
  - `pub fn new_capture(fps: u32) -> Box<dyn CaptureSource>`;
  - `pub fn create_encoder(p: &EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>>`;
  - `pub fn watch_windows(f: impl Fn() + Send + 'static) -> anyhow::Result<WatchHandle>`, with `pub type WatchHandle`;
  - `pub fn new_notifier() -> PlatformNotifier`, with `pub type PlatformNotifier: Notifier`;
  - `pub use …::{play, Sound}`;
  - `pub fn window_thumbnail(id) -> Option<WindowThumbnail>`;
  - `pub fn reveal_file(&Path) -> io::Result<()>` and `pub fn open_folder(&Path) -> io::Result<()>`. The Windows bodies are the existing `explorer.exe` code from `commands.rs` and `tray.rs`, moved here.
  - `device_of_window`, `work_area_of_device`, `primary_work_area`, `scale_of_device`;
  - `pub fn monitor_label(m: &MonitorInfo) -> String`: Windows is `device_name` without its `\\.\` prefix; macOS is `sr_mac::monitor_label` or else `"Display"`;
  - `pub fn system_language_is_russian() -> bool`;
  - `pub fn screen_capture_allowed() -> bool` (Windows: `true`), `pub fn request_screen_capture()` (Windows: no-op) and `pub fn open_privacy_settings() -> io::Result<()>` (Windows: `Ok(())`);
  - `pub fn pill_exclude_from_capture(w: &WebviewWindow) -> bool`, `pub fn pill_show_inactive(w: &WebviewWindow)` and `pub fn pill_hide(w: &WebviewWindow)`. The Windows bodies are the existing Win32 code from `indicator.rs:171-181, 270-285, 339-346`. The macOS bodies, on `ns_window()`:
    - exclude sets `sharingType = NSWindowSharingNone` and returns `true`;
    - show sets `level = NSStatusWindowLevel`, `collectionBehavior |= CanJoinAllSpaces | FullScreenAuxiliary | Stationary`, then `orderFrontRegardless`;
    - hide calls `orderOut(None)`.
  - `pub const TOAST_APP_ID` exists on Windows only and is used only inside `platform.rs`.
  - Temporary in this task: the macOS `new_capture` returns a source whose `start` fails with `anyhow!("capture not implemented yet")`, and `create_encoder` fails the same way.

- [ ] **Step 1: Write failing `sr-mac` tests** in `crates/mac/tests/display.rs`:
  - `monitors_are_in_pixels`: non-empty; `main.width == CGDisplayPixelsWide(CGMainDisplayID())`; every `device_name` parses as a UUID.
  - `work_area_inside_monitor`: for each monitor, `work_area_of_device(name)` lies within the monitor rect.
  - `language_check_does_not_panic`.

  And in `crates/mac/tests/windows_list.rs`:
  - `own_windows_not_listed`: no entry has our PID. Use `MacWindowSystem.list_windows()`; check the PIDs through a helper exported under `#[doc(hidden)] pub fn window_pid(id) -> Option<i32>`.
- [ ] **Step 2: Run** `cargo test -p sr-mac`. Expected: FAIL (crate missing).
- [ ] **Step 3: Implement** the `sr-mac` modules above, then `platform.rs`, then switch the app modules to it. Replace `MonitorEntry`'s use of the device name for display with a new field `label: String` from `platform::monitor_label`. In `app/ui/settings/core.js`, use `m.label` where `shortDevice(m.device_name)` is shown. For a stored preset whose monitor is absent, keep `shortDevice(device_name)`, and cut a UUID to its first 8 characters.
- [ ] **Step 4: Verify:**
  - `cargo test --workspace` PASS on macOS;
  - `cargo clippy --workspace --all-targets -- -D warnings` clean;
  - `cargo tauri dev` starts on macOS with the tray visible and the settings window open, and the monitor list shows names;
  - `cargo check -p sr-win --target x86_64-pc-windows-msvc` (run `rustup target add x86_64-pc-windows-msvc` first) passes, or the result is noted in the PR if the target cannot be checked from macOS.
- [ ] **Step 5: Commit** `refactor: platform facade; feat(mac): sr-mac windows, monitors, display, shell, sound`

### Task 5: ScreenCaptureKit capture (`SckCapture`)

**Files:** Create `crates/mac/src/capture.rs` and `crates/mac/tests/capture.rs`. Modify `crates/mac/Cargo.toml` (add `screencapturekit = { version = "12", features = ["macos_14_0"] }`) and `platform.rs` (real `new_capture`).

**Interfaces:**
- Produces:
  - `pub struct SckCapture`, `SckCapture::new(max_fps: u32)`, implementing `CaptureSource`;
  - `#[doc(hidden)] pub fn build_filter_spec(target: &CaptureTarget, own_pid: i32, content: &ShareableSnapshot) -> anyhow::Result<FilterSpec>`. `FilterSpec` and `ShareableSnapshot` are plain Rust structs (ids, PIDs, sizes), so the filter choice is unit-testable without the OS.
- Behaviour:
  - `start` fetches `SCShareableContent`. An error, or an empty display list, while `!screen_capture_allowed()` → `Err(PermissionDenied)` (Task 1 type).
  - `Window(id)` → a desktop-independent window filter for that `SCWindow`, with output size = frame × the window's display scale.
  - `Monitor`/`Region` → a display filter excluding the app whose PID is our own; output = display pixels.
  - Config: `pixelFormat = BGRA`, `minimumFrameInterval = 1/max_fps`, `showsCursor = cursor`, `queueDepth = 3`.
  - The output handler copies the `CVPixelBuffer` rows (minus row padding) into a `BgraFrame` and calls the sink. Frames whose `SCFrameStatus` is not `Complete` are skipped.
  - A stream error, or the window disappearing (stream stopped by the system), → the sink gets `CaptureEvent::Closed` once.
  - `stop` stops the stream synchronously. `Drop` calls `stop`.

- [ ] **Step 1: Failing tests:**
  - `filter_excludes_own_app`: a Monitor target → `FilterSpec::Display { excluded_pids }` contains `own_pid`.
  - `window_target_uses_window_filter`.
  - `unknown_window_is_error`.
  - `unknown_display_is_error`.
  - `#[ignore] captures_main_display_frames`: needs the permission; expects ≥ 3 frames in 2 s with `width` equal to the main display pixel width.
  - `#[ignore] stream_stop_sends_closed`: capture a throwaway window opened by the test through `NSWindow`; close it; expect `Closed` within 2 s.
- [ ] **Step 2:** `cargo test -p sr-mac --test capture` → FAIL.
- [ ] **Step 3:** Implement. Then run the ignored tests once by hand, after granting the terminal the permission: `cargo test -p sr-mac --test capture -- --ignored`.
- [ ] **Step 4:** All PASS. **Commit** `feat(mac): ScreenCaptureKit capture source`

### Task 6: VideoToolbox H.264 encoder

**Files:** Create `crates/mac/src/encoder.rs` and `crates/mac/tests/encoder.rs`. Modify `platform.rs` (real `create_encoder`).

**Interfaces:**
- Produces:
  - `pub struct VtEncoder`;
  - `pub fn create_encoder(p: &EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>>`, which tries hardware first;
  - `pub fn create_software_encoder(p: &EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>>`, which sets `EnableHardwareAcceleratedVideoEncoder = false`.
- Session properties:
  - `RealTime = true`;
  - `AllowFrameReordering = false`;
  - `ProfileLevel = H264_High_AutoLevel`, falling back to `Main_AutoLevel` if the property set fails;
  - `AverageBitRate = bitrate`;
  - `DataRateLimits = [bitrate * 1.5 / 8 bytes, 1 s]`;
  - `MaxKeyFrameInterval = fps * keyframe_interval_secs`;
  - `MaxKeyFrameIntervalDuration = keyframe_interval`;
  - `ExpectedFrameRate = fps`.
- Encoding:
  - Input: an `Nv12Frame` copied into an NV12 (`420YpCbCr8BiPlanarVideoRange`) `CVPixelBuffer` from the session's pixel buffer pool.
  - `encode` submits the frame, then calls `VTCompressionSessionCompleteFrames` up to `pts` only if more than 4 frames are pending. It drains a `Mutex<VecDeque<EncodedSample>>` filled by the output callback.
  - Samples: `data` = the block buffer bytes (already AVCC 4-byte lengths); `keyframe` = the `NotSync` attachment is absent; `pts`/`duration` from the sample timing.
  - `config()` = SPS/PPS from `CMVideoFormatDescriptionGetH264ParameterSetAtIndex`, captured on the first keyframe.
  - `request_keyframe` forces the next frame with `kVTEncodeFrameOptionKey_ForceKeyFrame`.
  - An error in a hardware encode sets a process-wide `HW_FAILED` flag; `create_encoder` then returns software only (the same idea as `sr-win`).

- [ ] **Step 1: Failing tests:**
  - `first_sample_is_keyframe_with_config`: 1280×720 @30, 30 gray frames; `config().is_some()` when the first sample is returned; `sps[0] & 0x1f == 7`.
  - `samples_are_avcc`: each sample's first 4 bytes, read as a big-endian length, are ≤ `data.len() − 4`.
  - `keyframe_interval_respected`: 2 s at fps 10 over 50 frames → keyframes at about frames 0, 20 and 40.
  - `request_keyframe_forces_idr`.
  - `encodes_min_and_max_sizes`: 64×64 and 4096×2304 both produce a sample.
  - `software_encoder_works`.
  - `output_plays_in_fmp4`: feed the samples to `sr_core::fmp4::Fmp4Writer` and assert that `sr_core::summarize` reports the frame count.
- [ ] **Step 2:** `cargo test -p sr-mac --test encoder` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:**
  - All PASS.
  - Manual check: in `cargo tauri dev` on macOS, grant the permission and create a Monitor preset. Hotkey Start, then Stop, gives an `.mp4` in `~/Movies/ScreenRecord` that plays in QuickTime and holds the pre-roll.
- [ ] **Step 5: Commit** `feat(mac): VideoToolbox H.264 encoder`

### Task 7: Notifications and tray-app behaviour

**Files:** Create `crates/mac/src/notify.rs`. Modify `platform.rs` and `main.rs` (activation policy). Create `app/src-tauri/Info.plist`.

**Interfaces:**
- Produces: `pub struct MacNotifier`, `MacNotifier::new() -> Self`, implementing `Notifier`.
  - On first use it requests `UNAuthorizationOptionAlert | Sound`.
  - It posts the request with title "Screen Replay" and body `n.text()`. When `n.opens_file()` is set, the path goes in `userInfo["path"]`.
  - A `UNUserNotificationCenterDelegate` (set once in `new`) reveals `userInfo["path"]` with `reveal_file` on click, and shows banners while the app is frontmost.
  - If `NSBundle.mainBundle.bundleIdentifier` is nil (an unbundled `cargo run`), it logs a warning once and does nothing.
- `main.rs` setup: `#[cfg(target_os = "macos")] app.set_activation_policy(tauri::ActivationPolicy::Accessory);`. `show_settings` already focuses the window, so there is nothing more to do.
- `Info.plist`: `LSUIElement = true` and `NSScreenCaptureUsageDescription` = "Screen Replay records the screen area you choose, keeping the last seconds in memory."

- [ ] **Step 1: Failing test:** `crates/mac/src/notify.rs` unit test `unbundled_notifier_is_noop`: `MacNotifier::new().notify(&Notice::NoFrames)` does not panic under `cargo test`.
- [ ] **Step 2:** Implement.
- [ ] **Step 3: Verify:**
  - `cargo test -p sr-mac` PASS.
  - Manual check: `cargo tauri build --debug --bundles app`, run the `.app`, make a recording. The "Saved" banner appears, clicking it reveals the file in Finder, and there is no Dock icon.
- [ ] **Step 4: Commit** `feat(mac): notifications, accessory activation policy`

### Task 8: Permission banner and flow in the settings window

**Files:** Modify `app/src-tauri/src/commands.rs` (two commands), `main.rs` (register them and request access at startup), `app/ui/index.html`, `app/ui/settings/main.js`, `app/ui/styles.css`, and `locales/*.json`.

**Interfaces:**
- Produces:
  - `#[tauri::command] pub fn get_capture_permission() -> bool` (= `platform::screen_capture_allowed()`);
  - `#[tauri::command] pub fn open_capture_settings() -> Result<(), String>`;
  - `#[tauri::command] pub fn restart_app(app: AppHandle)` (`app.restart()`).
- At setup, if `!screen_capture_allowed()`, call `request_screen_capture()` once.
- UI:
  - The settings page calls `get_capture_permission` on load and on every `EV_WINDOW_SHOWN`.
  - When it is false, a banner `#perm-banner` is shown above the content, with the text `ui.perm.text` and buttons `ui.perm.open` and `ui.perm.restart`.
  - On Windows the command always returns true, so the banner never shows.
- Keys:
  - `ui.perm.text`: en "Screen Recording permission is off. Without it Screen Replay can't capture the screen or see window titles." / ru "Разрешение «Запись экрана» выключено. Без него Screen Replay не может записывать экран и не видит заголовки окон."
  - `ui.perm.open`: en "Open System Settings" / ru "Открыть Системные настройки"
  - `ui.perm.restart`: en "Restart Screen Replay" / ru "Перезапустить Screen Replay"

- [ ] **Step 1: Failing test** in `commands.rs` tests: `capture_permission_true_off_macos`, with `#[cfg(not(target_os = "macos"))]`, asserts that `get_capture_permission()` is true. The existing `every_key_used_exists_in_en_json` guards the new keys.
- [ ] **Step 2:** Implement.
- [ ] **Step 3: Verify:** `cargo test --workspace` PASS. Manual check: revoke the permission for the dev app (`tccutil reset ScreenCapture com.screenrecord.app`) and launch. The system prompt and the banner appear; "Open System Settings" opens the right pane; granting it and pressing Restart makes the banner go away.
- [ ] **Step 4: Commit** `feat: Screen Recording permission banner`

### Task 9: Window thumbnails and window watcher

**Files:** Create `crates/mac/src/thumbnail.rs`, `crates/mac/src/watcher.rs` and `crates/mac/tests/thumbnail.rs`. Modify `platform.rs`.

**Interfaces:**
- Produces:
  - `pub struct WindowThumbnail { pub image_png: Option<Vec<u8>>, pub icon_png: Option<Vec<u8>>, pub minimized: bool }`. The fields are the same as in `sr-win`; `platform.rs` re-exports one or the other.
  - `pub fn window_thumbnail(id: WindowId) -> Option<WindowThumbnail>`:
    - `None` if the window is not alive;
    - the image comes from `SCScreenshotManager.captureImage(contentFilter:configuration:)` for the window, fitted in 320×200, blocking on a channel with a 2 s timeout;
    - the icon is `NSRunningApplication.icon` drawn at 32×32 into a bitmap rep, as PNG;
    - `minimized` is the result of `is_minimized`, and then there is no image.
  - `pub struct WatchHandle` (drop stops and joins) and `pub fn watch_windows(on_change: impl Fn() + Send + 'static) -> anyhow::Result<WatchHandle>`. A thread polls every 1 s; the snapshot is a sorted `Vec<(WindowId, String)>` from `MacWindowSystem.list_windows()`, and `on_change` fires when it differs from the previous one. The first poll only records the snapshot.
  - Extract the diff as `fn changed(prev: &[(WindowId, String)], next: &[(WindowId, String)]) -> bool` for unit tests.

- [ ] **Step 1: Failing tests:**
  - `changed_detects_new_closed_and_renamed`;
  - `changed_ignores_order`;
  - `watch_drops_cleanly` (drop within 1.5 s);
  - `#[ignore] thumbnail_of_finder_window`: the image is `Some` with width ≤ 320 and the icon is `Some`.
- [ ] **Step 2:** Implement.
- [ ] **Step 3: Verify:** `cargo test -p sr-mac` PASS. Manual check: the window picker shows previews and icons. A window preset bound to a closed app re-binds within about 1 s after the app is reopened.
- [ ] **Step 4: Commit** `feat(mac): window thumbnails and window watcher`

### Task 10: Hotkey labels, bundling, README and acceptance

**Files:**
- Modify `app/ui/settings/fields.js`: display only. On Mac (`navigator.userAgent.includes('Mac')`), show `Super` as `Cmd` and `Alt` as `Option`; the stored strings are unchanged.
- Create `app/src-tauri/tauri.macos.conf.json`:
  - `bundle.targets: ["app","dmg"]`;
  - `bundle.icon` adds `icons/icon.icns`;
  - `bundle.macOS.minimumSystemVersion: "14.0"`;
  - `bundle.macOS.signingIdentity: "-"`.

  The `APPLE_SIGNING_IDENTITY` environment variable overrides the identity. Tauri merges this file on macOS only, so `tauri.conf.json` stays as it is.
- Modify `README.md`:
  - macOS requirements;
  - build: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`, then `cargo tauri build --target universal-apple-darwin`;
  - the one-time self-signed "Screen Replay Dev" certificate, step by step in Keychain Access → Certificate Assistant → Create a Certificate → Code Signing, and `export APPLE_SIGNING_IDENTITY="Screen Replay Dev"`;
  - a "For friends" install section;
  - paths: `~/Library/Application Support/ScreenRecord`, `~/Movies/ScreenRecord`;
  - the layout table: add `crates/mac`.
- Modify `docs/acceptance.md`: add a macOS section that mirrors each Windows check, plus the permission flow and the "Gatekeeper first launch" check.

- [ ] **Step 1:** Make the changes.
- [ ] **Step 2: Verify:**
  - `cargo tauri build --target universal-apple-darwin` produces `.dmg` and `.app`;
  - `lipo -archs` on the binary shows `x86_64 arm64`;
  - `codesign -dv` shows the signature;
  - the app from the `.dmg` launches and records.
- [ ] **Step 3:** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass. **Commit** `feat(mac): bundling, hotkey labels, docs`

### Task 11: Pull request

- [ ] Push `feat/macos-support` and open a PR against `main`. The description includes:
  - a summary;
  - what was verified on macOS (automatic and manual);
  - the outcome of the Windows-target `cargo check`;
  - an explicit checklist for the author to run on Windows: `cargo test --workspace`, `cargo tauri dev` and `docs/acceptance.md`.
