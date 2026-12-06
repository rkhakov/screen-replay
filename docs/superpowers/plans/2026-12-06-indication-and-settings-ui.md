# Recording indication and new settings window: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make the recording state obvious through four channels: an on-screen pill excluded from capture, start, stop and save toasts, sounds, and a three-state tray icon. Each channel can be configured. Also add a theme setting and replace the settings window with a modern Windows 11 style UI that autosaves.

**Architecture:**
- Indication lives entirely in the app; the engine does not change. The app reacts to the engine's `on_state` transitions and its `Notice`s.
- A pure, unit-tested `indication` module turns (previous state, new state, settings) into actions. Thin Tauri glue executes those actions: the pill window, toasts, sounds and the tray.
- Win32 helpers go into sr-win: target monitor work area, exclude-from-capture, playing sounds.
- The settings UI stays plain HTML/CSS/JS with no bundler.

**Tech stack:** Rust; Tauri 2; `windows` 0.101 (sr-win); plain JS/CSS.

**Spec:** `docs/superpowers/specs/2026-12-06-indication-and-settings-ui-design.md`. The base spec, `docs/superpowers/specs/2026-12-05-screen-record-design.md`, still applies wherever the new spec says nothing.

## Global constraints

- Every user-visible text is in Russian. Rust-side notice texts live in `sr_core::notices`. Errors shown to the user are Russian-led.
- Old `settings.json` files must load unchanged. New fields use `#[serde(default)]` with these defaults:
  - `indication`: `{overlay: true, overlay_corner: "top_right", notify_start: true, notify_stop: true, notify_saved: true, sounds: false}`
  - `theme`: `"system"`
  - Enum values are serialized snake_case: `top_left|top_right|bottom_left|bottom_right` and `system|light|dark`.
- The pill must never appear in a recording: `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)`. If that call fails, the pill is never shown and one line goes to the log.
- The pill never takes focus or clicks: no focus, ignore cursor events, always on top, skip taskbar, no decorations, transparent.
- Error notices are always toasted, whatever the toggles say. The toggles gate only these:
  - the "recording started" toast;
  - the "stopping, finishing N s" toast;
  - `Notice::Saved`.
- No external network assets. Icons are inline SVG. Keep the existing CSP and the `core:default` capability. Add a permission only if the new windows need one, and say so in the report.
- Engine, capture, encoder and muxer code are untouched. Logging goes through the `log` crate (`app/src-tauri/src/logfile.rs` exists).
- Must stay clean: `cargo test --workspace`, `cargo fmt --all`, `cargo clippy --workspace --all-targets` with no warnings.
- Commit on `feat/screen-record`. Never push.

## Review focus

1. **Stop during the tail.** Stop pressed with post-roll 0 goes Recording → Ready directly. The expected result is a stop sound, no "finishing" toast, a hidden pill, then "saved".
2. **Recording without saving.** Recording ends in a failure (`RecordingInterrupted`, `SaveFailed`, `NoFrames`, `EncoderFailed`). The pill hides at once and does not show "Saved". The error toast shows even if `notify_saved` is false.
3. **Indication changes during recording.** Changing indication or theme settings mid-recording must work. The engine-bound settings stay locked.
4. **Autosave with an invalid field.** An invalid fps or a duplicate hotkey must not save the invalid value. Every other valid change still saves, and the error shows next to the field.
5. **Pill monitor.** The pill goes to the monitor of the target. If no monitor is found (window not matched, monitor gone), it uses the primary monitor's work area. DPI other than 100% gives a correct size and margin.

---

### Task 1: Settings fields and notice texts (sr-core)

**Files:**
- Modify: `crates/core/src/settings.rs`, `crates/core/src/notices.rs`, `crates/core/src/lib.rs` (re-exports)

**Interfaces:**
- Produces:
  - `pub enum Corner { TopLeft, TopRight, BottomLeft, BottomRight }`, default `TopRight`.
  - `pub enum Theme { System, Light, Dark }`, default `System`.
  - `pub struct Indication { overlay: bool, overlay_corner: Corner, notify_start: bool, notify_stop: bool, notify_saved: bool, sounds: bool }`, with `#[serde(default)]` and the defaults from Global constraints.
  - `Settings.indication: Indication` and `Settings.theme: Theme`.
  - All of these derive `Debug, Clone, Copy (where possible), PartialEq, Eq, Serialize, Deserialize`, use `#[serde(rename_all = "snake_case")]`, and are re-exported from the crate root.
  - `Notice::RecordingStarted`, text "Recording started".
  - `Notice::Finishing(u32)`, text "Stopped — finishing for {n} more s".
  - `pub fn Notice::is_error(&self) -> bool`. True for `SaveFailed`, `RecordingInterrupted`, `NoFrames` and `EncoderFailed`. The caller uses it to hide the pill.

- [ ] Tests first:
  - `old_settings_json_gets_indication_defaults`: parse a JSON with no `indication` or `theme`, assert the defaults.
  - `indication_roundtrip`: serialize, then parse, and get the same value; also check that `"overlay_corner":"bottom_left"` parses.
  - `notice_texts_new`: exact Russian strings.
  - `is_error_classification`: covers every variant.
  - Run them and see RED, then implement, then GREEN.
- [ ] Commit `feat(core): indication and theme settings, start/finishing notices`

### Task 2: Win32 helpers (sr-win)

**Files:**
- Create: `crates/win/src/display.rs`, `crates/win/src/sound.rs`, `crates/win/assets/start.wav`, `crates/win/assets/stop.wav`
- Modify: `crates/win/src/lib.rs`, `crates/win/Cargo.toml` (windows features: `Win32_Media_Audio` for `PlaySoundW`, plus anything else needed)

**Interfaces:**
- Produces, all `pub`:
  - `fn work_area_of_device(device_name: &str) -> Option<sr_core::Rect>`: the monitor's work area (`rcWork`) in virtual-screen physical pixels.
  - `fn primary_work_area() -> sr_core::Rect`.
  - `fn device_of_window(id: WindowId) -> Option<String>`: `MonitorFromWindow(MONITOR_DEFAULTTONEAREST)` gives the GDI device name.
  - `fn scale_of_device(device_name: &str) -> f64`: `GetDpiForMonitor` effective DPI / 96, with a fallback of 1.0.
  - `fn exclude_from_capture(hwnd: isize) -> bool`: `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`, true on success.
  - `enum Sound { Start, Stop }` and `fn play(sound: Sound)`: `PlaySoundW(SND_MEMORY|SND_ASYNC|SND_NODEFAULT)` on bytes embedded with `include_bytes!`. Errors are ignored and logged.
- The WAVs are about 120 ms each, 16-bit mono 22050 Hz, quiet (peak about −12 dBFS), with short fades:
  - Start: rising two-tone, 660 Hz then 880 Hz.
  - Stop: falling, 880 Hz then 660 Hz.
  - Generate them once with a small throwaway script, which is not committed, and commit only the `.wav` files.
  - Each must be a valid RIFF/WAVE header, under 16 KB.

- [ ] Tests first, in `crates/win/tests/display.rs`. The real-hardware style of the existing sr-win tests is fine.
  - `primary_work_area_nonempty`.
  - `work_area_of_each_monitor`: for every monitor in `WinWindowSystem.monitors()`, `work_area_of_device` is Some, inside the monitor bounds, and non-empty.
  - `device_of_test_window`: spawn the existing `test_window` example helper, the same way as `tests/common/mod.rs`. Its device is one of the monitors.
  - `exclude_from_capture_on_test_window_succeeds`.
  - `wav_assets_valid`: RIFF/WAVE magic and size under 16 KB.
  - `scale_of_device_reasonable`: 1.0 to 4.0.
  - `play` is not auto-tested because it is audible. Make `play` no-op-safe.
- [ ] Commit `feat(win): monitor work area, capture exclusion and sounds`

### Task 3: Indication: pill window, toasts, sounds, tray (app)

**Files:**
- Create:
  - `app/src-tauri/src/indication.rs`: the pure model and its unit tests.
  - `app/src-tauri/src/indicator.rs`: the pill window glue.
  - `app/ui/indicator.html`, `app/ui/indicator.js`, `app/ui/indicator.css`.
  - `app/src-tauri/icons/finishing.png`: amber, same size and style as `recording.png`.
- Modify:
  - `app/src-tauri/src/main.rs`: wrap the notifier, react to `on_state`.
  - `app/src-tauri/src/tray.rs`: the third icon and the Tail header "Finishing…".
  - `app/src-tauri/tauri.conf.json`: the `indicator` window definition, or create it in code.
  - `app/src-tauri/capabilities/default.json`: only if needed.

**Interfaces:**
- Consumes:
  - From Task 1: `Indication`, `Corner`, `Notice::{RecordingStarted, Finishing, is_error}`.
  - From Task 2: `work_area_of_device`, `primary_work_area`, `device_of_window`, `scale_of_device`, `exclude_from_capture`, `sound::{play, Sound}`.
  - From sr-core: `match_window`.
- Produces:
  - `indication::on_transition(prev: RecState, next: RecState, ind: &Indication, post_roll_secs: u32) -> Vec<Action>`.
  - `indication::on_notice(n: &Notice, ind: &Indication) -> (bool /*toast it*/, Option<Action>)`.
  - `enum Action { ShowRecording, ShowFinishing { secs: u32 }, ShowSaved, HidePill, Toast(Notice), Sound(SoundKind) }`, where `SoundKind { Start, Stop }`.
- Transition rules. The pill actions apply only if `ind.overlay`; the toasts only if their toggle is on; the sounds only if `ind.sounds`.
  - `NoTarget|Ready → Recording`: ShowRecording, Toast(RecordingStarted), Sound(Start).
  - `Recording → Tail`: ShowFinishing{secs: post_roll_secs}, Toast(Finishing(post_roll_secs)), Sound(Stop).
  - `Recording → Ready|NoTarget` (post-roll 0, or a failure): Sound(Stop). The pill keeps its state until the notice arrives.
  - `Tail → Ready|NoTarget`: nothing. The pill waits for the notice.
- Notice rules:
  - `Saved`: toast if `notify_saved`; action ShowSaved if overlay.
  - `RecordingInterrupted`, `SaveFailed`, `NoFrames`, `EncoderFailed`: toast always; action HidePill.
  - Everything else: toast always; no action.
  - Safety net: when the state becomes Ready or NoTarget and no notice arrives within 3 s, hide the pill.
- Pill window, label `indicator`:
  - Created hidden at startup: transparent, `decorations:false`, `alwaysOnTop`, `skipTaskbar`, `focus:false`, `resizable:false`, `shadow:false`, size about 200×40 CSS px.
  - After creation: `set_ignore_cursor_events(true)`; get the HWND (`window.hwnd()`) → `exclude_from_capture`; if that fails, mark the pill unavailable and log it.
  - Position: compute the device of the active preset's target.
    - Window preset: `match_window` over `WinWindowSystem.list_windows()`; if Unique, `device_of_window`.
    - Monitor and Region presets: their `device_name`.
    - Fallback: `primary_work_area`.
    - Place it in the chosen corner of the work area with a margin of `16 * scale_of_device` physical px. Use physical position and size APIs.
  - Recompute the position on each ShowRecording.
- JS gets `indicator://show` events with `{kind: "recording"|"finishing"|"saved", secs?}`:
  - recording: `REC mm:ss` ticking from the event time;
  - finishing: countdown `Finishing… m:ss`, floored at 0:00;
  - saved: "Saved" for 2 s, then it asks Rust to hide (`indicator_hide` command) or emits.
  - Colors are fixed red, amber and green, readable on any background, and do not depend on the theme.
  - Respect `prefers-reduced-motion`; the only motion is a soft pulse of the red dot.
- Tray: `RecState::Tail` uses `finishing.png` and the header "Finishing…". Recording keeps `recording.png`.
- Toasts:
  - The engine's notifier becomes a wrapper `AppNotifier` holding `Arc<Mutex<Settings>>` and an `AppHandle`. It applies `on_notice`: it toasts through `ToastNotifier` when told to, and runs the action on the main thread.
  - Start and finishing toasts come from `on_transition` and go through the same `ToastNotifier`.
  - Sounds call `sr_win::sound::play` off the main thread or async; `PlaySoundW` with `SND_ASYNC` is fine.

- [ ] Tests first, in `indication.rs` unit tests:
  - every transition rule;
  - each toggle off suppresses only its own action;
  - error notices always toast and hide the pill;
  - `Saved` with `notify_saved` false: no toast, ShowSaved still happens if the overlay is on;
  - overlay off: no pill actions at all.
  - Pure tests for the corner placement math: `pill_position(work: Rect, corner, pill_w, pill_h, margin) -> (i32, i32)`.
- [ ] Manual check by the implementer: run the debug app (`cargo tauri dev` or the built exe), start and stop a recording with hotkeys, take screenshots or read the log, and confirm the pill shows and the files are recorded. Then record a Monitor preset with the pill visible and verify by extracting a frame or eyeballing it that the pill is not in the video. If the GUI can't be driven, say so in the report.
- [ ] Commit `feat(app): recording indicator pill, start/stop toasts, sounds, tail tray icon`

### Task 4: New settings window: sidebar, cards, autosave, theme (app UI)

**Files:**
- Rewrite: `app/ui/index.html`, `app/ui/styles.css`, `app/ui/settings.js`.
  - If `settings.js` would exceed about 600 lines, split it into `app/ui/settings/*.js` modules loaded as plain `<script>`s, for example `nav.js`, `presets.js`, `fields.js`, `autosave.js`.
- Modify:
  - `app/src-tauri/src/commands.rs`: add the `save_ui_settings(indication, theme)` command, allowed during recording; add `open_log_folder`; field errors already exist.
  - `app/src-tauri/src/main.rs`: register the commands; apply the theme at startup.
  - `app/ui/region.html` and `region.js`/CSS: make sure the region overlay is still usable; keep its behavior.

**Interfaces:**
- Consumes:
  - existing commands: `get_settings`, `save_settings`, `get_state`, `get_hotkey_status`, `list_windows`, `count_matches`, `list_monitors`, `memory_estimate`, `pick_folder`, `pick_region`;
  - events `EV_REC_STATE` and `EV_ACTIVE_PRESET`;
  - `Theme` and `Indication` from Task 1.
- Produces:
  - `save_ui_settings(indication: Indication, theme: Theme) -> Result<(), String>`. It updates only those two fields in the shared settings, saves the file, and applies the theme to all windows with `set_theme(None|Some(Light)|Some(Dark))`. It is not refused while recording and does not send `SettingsChanged` to the engine.
  - `open_log_folder()` opens the log directory in Explorer.

**UI requirements**, from spec §6:
- **Layout.** Left sidebar of about 180 px with five sections, each with an inline SVG icon: Presets, Recording, Indication, Hotkeys, General. The autosave status sits at the bottom of the sidebar. The right pane holds the section title and cards. The window's minimum size is fixed, and only the pane scrolls.
- **Look.**
  - Windows 11 style: Segoe UI Variable/Segoe UI, 8 px radii, hairline borders, cards with rows (icon, label + hint, control on the right).
  - Toggle switches instead of checkboxes; segmented control for the corner and the theme; number steppers.
  - Accent color `#0067C0` in light, `#4CC2FF` in dark.
  - Light and dark palettes through CSS variables: `[data-theme=light|dark]` set from settings; for "system", follow `prefers-color-scheme` live.
  - Keyboard focus is visible.
- **Presets.**
  - A card per preset: type icon, name, target description, an "Active" badge on the active one.
  - Buttons: "Make active" (hidden on the active one), "Edit", "Delete" (with a confirm dialog).
  - An "Add" button with a menu: Window / Region / Monitor.
  - The empty state is an invitation with the same three buttons.
  - The preset editor dialog keeps its current behavior and fields but uses the new styling.
- **Recording.** Pre-roll / post-roll (s) with the memory estimate shown under them, Frames per second, Cursor (toggle), Folder (path plus "Browse…").
- **Indication.** Pill (toggle) plus the corner segmented control, shown disabled when the pill is off; three toast toggles, each with a hint; Sound (toggle). An explanatory hint under the pill toggle: "Not captured in the video".
- **Hotkeys.** Three capture fields with busy and invalid warnings, as now.
- **General.** Theme (System / Light / Dark); Autostart; Log (path plus "Open folder").
- **Autosave.**
  - Debounce of about 400 ms after the last edit.
  - Engine fields go through `save_settings`; indication and theme go through `save_ui_settings`.
  - The status reads "Saving…", "Saved", or "Some settings have errors" (red).
  - Field errors from `save_settings` show under the right field. An invalid field is not sent: keep the last valid value server-side, mark the field, and save the rest.
  - Preset add, edit and delete save immediately.
- **While recording.** A banner, "Recording in progress — changes are unavailable until it ends", shows on the engine-bound sections, and their controls are disabled. Indication and Theme stay live.

- [ ] Tests first, Rust side:
  - `save_ui_settings` updates only indication and theme and works while `recording` is true (unit-test the pure helper that merges into Settings);
  - a theme mapping helper `theme_to_tauri(Theme) -> Option<tauri::Theme>`.
- [ ] Manual check by the implementer: run the app, open each section, take screenshots of light and dark, edit fields, and confirm autosave writes `settings.json` (read the file); confirm an invalid fps shows the error and is not saved. Put the screenshots in `.superpowers/sdd/2026-12-06-indication-and-settings-ui/screens/`, which is not committed, and list them in the report.
- [ ] Update `docs/acceptance.md`. Add checks for:
  - the pill in each corner and on each monitor;
  - the pill absent from region and monitor recordings;
  - the toggles;
  - the sounds;
  - the tail icon;
  - the theme switching;
  - autosave.
- [ ] Commit `feat(ui): redesigned settings window with autosave and theme`
