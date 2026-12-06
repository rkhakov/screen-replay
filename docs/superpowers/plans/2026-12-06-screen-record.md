# Screen Record — implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Windows tray app that continuously buffers the chosen window/region/monitor and, on a hotkey, saves an MP4 with N seconds before "start" and M seconds after "stop".

**Architecture:** A Cargo workspace of three parts. `sr-core` — all OS-independent logic (settings, window matching, frames, frame pacing, ring buffer, fMP4 writer, recording state machine, engine) behind the traits `CaptureSource` / `VideoEncoder` / `WindowSystem` / `Notifier`; tested on fakes. `sr-win` — the trait implementations for Windows (WGC, Media Foundation, WinEvent, toast notifications). `app` — Tauri 2: tray, hotkeys, a settings window in plain HTML/JS with no bundler.

**Tech Stack:** Rust stable (MSVC), Tauri 2 (+ plugins `global-shortcut`, `single-instance`, `autostart`, `dialog`), crate `windows` (0.58+), `windows-capture` 1.x, `tauri-winrt-notification`, `serde`/`serde_json`, `uuid`, `chrono`, `dirs`, `crossbeam-channel`, `anyhow`/`thiserror`.

**Spec:** `docs/superpowers/specs/2026-12-05-screen-record-design.md`

## Global Constraints

- Windows 10 1903+ / Windows 11; no yellow border where the OS allows it, otherwise with the border (not an error).
- Output: MP4 (fragmented), H.264, no audio track; plays in "Movies & TV"/Media Player and Chrome/Edge.
- Encoding: a hardware H.264 MFT, falling back to the software MS H.264 Encoder MFT.
- Default FPS 30, range 1–60. The cursor is recorded by default.
- N (before) and M (after): 0–300 s, default 60/60, common to all presets. N=0 → no capture runs while there is no recording.
- Keyframe interval 1 s. Default bitrate `w*h*fps/10` bit/s, clamped to 2–40 Mbit/s.
- Output frame sizes are even, minimum 64×64.
- Default folder `%USERPROFILE%\Videos\ScreenRecord`; name `<preset>_YYYY-MM-DD_HH-MM-SS.mp4` (local time of the "start" press).
- Settings: `%APPDATA%\ScreenRecord\settings.json`.
- Default hotkeys: start `Ctrl+Shift+F9`, stop `Ctrl+Shift+F10`, next preset `Ctrl+Shift+F11`; all three must differ.
- Exactly one preset is active; switching during a recording/tail is forbidden.
- Never guess the window: bind only on exactly one match.
- Notification texts come only from `sr_core::notices` (Task 2).
- Platform code (`windows`, WGC, MF) lives only in `sr-win`. `sr-core` compiles without Windows dependencies.

## Review Focus

1. **A title change of the bound window** (switching browser tabs) must not unbind the preset and must not cause notifications. → test in Task 9.
2. **Odd and tiny window sizes, DPI scaling** (a 801×601 window, 10×10, maximized on 4K at 150%) → the output is always even and ≥64, the frame is fitted without panics. → test in Task 4.
3. **The folder cannot be created / cannot be written to** (the path points to a file, the disk is full) → the notification "Could not save the recording…", the engine returns to buffering instead of crashing. → test in Task 9.
4. **Sleep/wake, a clock jump** → the frame pacer does not emit thousands of frames at once; the time in the clip is continuous. → test in Task 5.
5. **A preset name with invalid characters (`a/b:c?`) and two clips in the same second** → the name is sanitized, the second file gets the suffix `_2`. → test in Task 2.

---

## File structure

```
Cargo.toml                         workspace: crates/core, crates/win, app/src-tauri
crates/core/src/lib.rs             re-exports the modules
crates/core/src/settings.rs        Settings, Preset, PresetTarget, validation, load/save
crates/core/src/naming.rs          file name, sanitizing, suffixes
crates/core/src/notices.rs         Notice + notification texts
crates/core/src/matcher.rs         matching windows to a preset
crates/core/src/frame.rs           BgraFrame, Nv12Frame, crop/letterbox/conversion, output_size
crates/core/src/pacer.rs           constant FPS
crates/core/src/h264.rs            Annex B → AVCC, SPS/PPS extraction
crates/core/src/ringbuffer.rs      GOP ring buffer
crates/core/src/fmp4.rs            fMP4 writer
crates/core/src/recorder.rs        recording state machine
crates/core/src/platform.rs        OS traits + shared types
crates/core/src/engine.rs          engine: ties everything together, Engine::handle/tick + spawn_engine
crates/core/src/fakes.rs           trait fakes (feature "fakes")
crates/core/tests/engine.rs        engine scenario tests
crates/win/src/{lib,windows_list,monitors,win_events,capture,encoder,notify}.rs
crates/win/tests/{windows_list,capture,encoder}.rs
crates/win/examples/smoke.rs       manual pipeline check
app/src-tauri/src/{main,state,tray,hotkeys,commands}.rs
app/src-tauri/tauri.conf.json
app/ui/{index.html,settings.js,styles.css,region.html,region.js}
```

---

### Task 1: Tooling and workspace scaffold

**Files:**
- Create: `Cargo.toml`, `.gitignore`, `crates/core/Cargo.toml`, `crates/core/src/lib.rs`, `crates/win/Cargo.toml`, `crates/win/src/lib.rs`

**Interfaces:**
- Produces: crates `sr-core` (feature `fakes`), `sr-win` (depends on `sr-core`).

- [ ] **Step 1: Install Rust (MSVC) and check the C++ build tools**

Run: `winget install --id Rustlang.Rustup -e` then `rustup default stable-x86_64-pc-windows-msvc`
Run: `"C:/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe" -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property displayName`
Expected: `rustc --version` prints a version; vswhere prints "Visual Studio Community 2022". If vswhere is empty, stop and ask the user to install the "Desktop development with C++" component (that is the user's action in the VS installer).

- [ ] **Step 2: `git init`, a workspace with two empty crates, `.gitignore` (`target/`, `app/src-tauri/gen/`)**

- [ ] **Step 3: Check**

Run: `cargo test --workspace`
Expected: the build succeeds, 0 tests, 0 errors.

- [ ] **Step 4: Commit** — `chore: workspace scaffold`

---

### Task 2: Settings, file names, notification texts

**Files:**
- Create: `crates/core/src/settings.rs`, `crates/core/src/naming.rs`, `crates/core/src/notices.rs`
- Test: in the same files (`#[cfg(test)]`)

**Interfaces:**
- Produces:
  - `pub type PresetId = uuid::Uuid;`
  - `pub struct Preset { pub id: PresetId, pub name: String, pub target: PresetTarget }`
  - `pub enum PresetTarget { Window { exe_name: String, title_contains: String }, Monitor { device_name: String, width: u32, height: u32 }, Region { device_name: String, monitor_width: u32, monitor_height: u32, rect: Rect } }`
  - `pub struct Rect { pub x: i32, pub y: i32, pub w: u32, pub h: u32 }`
  - `pub struct Hotkeys { pub start: String, pub stop: String, pub next_preset: String }` (the string format of the global-shortcut plugin, e.g. `"Ctrl+Shift+F9"`)
  - `pub struct Settings { pub pre_roll_secs: u32, pub post_roll_secs: u32, pub fps: u32, pub capture_cursor: bool, pub output_dir: PathBuf, pub hotkeys: Hotkeys, pub autostart: bool, pub presets: Vec<Preset>, pub active_preset: Option<PresetId> }` — `Default` per the Global Constraints; serde with `#[serde(default)]` at struct level.
  - `Settings::validate(&self) -> Result<(), SettingsError>`; `Settings::load(path: &Path) -> Settings` (missing/corrupt file → `Default`, a corrupt file is renamed to `settings.json.bak`); `Settings::save(&self, path: &Path) -> io::Result<()>` (via a temporary file + rename); `Settings::active(&self) -> Option<&Preset>`; `Settings::next_preset_id(&self) -> Option<PresetId>` (cyclic).
  - `pub fn buffer_memory_estimate_bytes(w: u32, h: u32, fps: u32, secs: u32) -> u64` = `default_bitrate(w,h,fps)/8*secs`; `pub fn default_bitrate(w: u32, h: u32, fps: u32) -> u32`.
  - `naming::file_name(preset_name: &str, started: chrono::NaiveDateTime) -> String`; `naming::unique_path(dir: &Path, file_name: &str) -> PathBuf`.
  - `pub enum Notice { PresetNotFound(String), PresetFound(String), PresetSwitched(String), SwitchBlocked, Minimized, WindowClosed(String), ResizeRestart, Saved(PathBuf), SaveFailed(String), MonitorChanged(String), NoPresets }` + `impl Notice { pub fn text(&self) -> String; pub fn opens_file(&self) -> Option<&Path> }`.

Texts (exact):
| Notice | text() |
|---|---|
| PresetNotFound(n) | `Preset “{name}” can't find its window — set it up again` |
| PresetFound(n) | `Preset “{name}” found its window` |
| PresetSwitched(n) | `Active preset: {name}` |
| SwitchBlocked | `Recording in progress — you can switch presets after it's saved` |
| Minimized | `The window is minimized — it won't be visible in the recording` |
| WindowClosed(n) | `The window of preset “{name}” was closed` |
| ResizeRestart | `The window was resized — the time before is buffering again` |
| Saved(p) | `Recording saved: {file}` |
| SaveFailed(e) | `Couldn't save the recording: {error}` |
| MonitorChanged(n) | `The monitor of preset “{name}” changed — set it up again` |
| NoPresets | `No active preset — create one in Settings` |

- [ ] **Step 1: Tests**

```rust
#[test] fn defaults_match_spec() { let s = Settings::default();
  assert_eq!((s.pre_roll_secs, s.post_roll_secs, s.fps, s.capture_cursor, s.autostart), (60, 60, 30, true, false));
  assert_eq!(s.hotkeys.start, "Ctrl+Shift+F9"); assert!(s.output_dir.ends_with("Videos\\ScreenRecord") || s.output_dir.ends_with("Videos/ScreenRecord")); }
#[test] fn validate_rejects_out_of_range() { /* pre 301, post 301, fps 0, fps 61, identical hotkeys start==stop → Err; 300/300/60 → Ok */ }
#[test] fn load_missing_or_corrupt_gives_default() { /* tempdir; garbage in the file → Default and settings.json.bak appears */ }
#[test] fn save_load_roundtrip_all_target_kinds() { /* one preset of each type */ }
#[test] fn next_preset_cycles() { /* 3 presets: a→b→c→a; no presets → None */ }
#[test] fn file_name_format() { assert_eq!(file_name("Browser", dt(2026,12,5,14,30,12)), "Browser_2026-12-05_14-30-12.mp4"); }
#[test] fn file_name_sanitizes() { assert_eq!(file_name("a/b:c?*", dt(..)), "a_b_c__2026-..."); assert!(file_name("  ", dt(..)).starts_with("record_")); }
#[test] fn unique_path_adds_suffix() { /* file X.mp4 exists → X_2.mp4; X_2 exists too → X_3.mp4 */ }
#[test] fn bitrate_clamped() { assert_eq!(default_bitrate(1920,1080,30), 6_220_800); assert_eq!(default_bitrate(64,64,1), 2_000_000); assert_eq!(default_bitrate(7680,4320,60), 40_000_000); }
#[test] fn notice_texts() { assert_eq!(Notice::Minimized.text(), "The window is minimized — it won't be visible in the recording"); assert_eq!(Notice::Saved("C:/v/a.mp4".into()).text(), "Recording saved: a.mp4"); }
```
Invalid characters in the name: `<>:"/\|?*` and control characters → `_`; empty after trim → `record`.

- [ ] **Step 2: `cargo test -p sr-core` → FAIL (no modules)**
- [ ] **Step 3: Implement**
- [ ] **Step 4: `cargo test -p sr-core` → PASS**
- [ ] **Step 5: Commit** — `feat(core): settings, naming, notices`

---

### Task 3: Window matching

**Files:**
- Create: `crates/core/src/platform.rs` (only the types below; the traits come in Task 9), `crates/core/src/matcher.rs`

**Interfaces:**
- Produces:
  - `pub struct WindowId(pub isize);` (Copy, Eq, Hash) — HWND.
  - `pub struct WindowInfo { pub id: WindowId, pub exe_name: String, pub title: String }`
  - `pub enum MatchResult { Unique(WindowId), NotFound, Ambiguous(usize) }`
  - `pub fn match_window(exe_name: &str, title_contains: &str, windows: &[WindowInfo]) -> MatchResult` — the exe is compared case-insensitively by file name; the title is a case-insensitive substring (Unicode `to_lowercase`); an empty substring matches any title.
  - `pub fn suggest_title_part(title: &str) -> String` — for auto-fill: the whole title, without the trailing ` - <app name>` if there is one (the last ` - ` / ` — `); trimmed.

- [ ] **Step 1: Tests** — `unique_match`, `exe_case_insensitive` (`Chrome.EXE` ≈ `chrome.exe`), `title_substring_case_insensitive_cyrillic` (deliberately Cyrillic data to exercise Unicode lowercasing: «ПРОЕКТ» in «Мой проект - Chrome»), `two_matches_is_ambiguous` (→ `Ambiguous(2)`), `no_match` (→ `NotFound`), `empty_title_part_matches_exe_only`, `suggest_strips_app_suffix` (`"Docs — My project - Google Chrome"` → `"Docs — My project"`).
- [ ] **Step 2: FAIL → Step 3: implement → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): window matcher`

---

### Task 4: Frames — crop, fit, NV12

**Files:**
- Create: `crates/core/src/frame.rs`

**Interfaces:**
- Produces:
  - `pub struct BgraFrame { pub width: u32, pub height: u32, pub data: Vec<u8> }` (stride = width*4)
  - `pub struct Nv12Frame { pub width: u32, pub height: u32, pub data: Vec<u8> }` (the Y plane, then UV, size `w*h*3/2`)
  - `pub fn output_size(src_w: u32, src_h: u32) -> (u32, u32)` — rounds down to even, minimum 64.
  - `pub fn crop(src: &BgraFrame, rect: Rect) -> BgraFrame` — rect is clamped to the frame bounds.
  - `pub fn letterbox_to_nv12(src: &BgraFrame, out_w: u32, out_h: u32) -> Nv12Frame` — scaling that keeps proportions (bilinear or nearest neighbor — the implementer's choice; BT.709 limited range color accuracy), centered, black bars (Y=16, UV=128). If `src` has the same size, no scaling.

- [ ] **Step 1: Tests** — `output_size_even_and_min` (801×601→800×600, 10×10→64×64, 3840×2160→3840×2160), `crop_clamps_to_frame`, `same_size_white_is_white` (white BGRA → all Y≈235, UV≈128), `letterbox_wide_source_has_black_bars_top_bottom` (a red 200×50 source → a 100×100 output: rows 0..24 have Y=16, the center is not 16), `tiny_source_does_not_panic` (1×1 → 64×64), `nv12_len` (`w*h*3/2`).
- [ ] **Step 2: FAIL → Step 3: implement → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): frame crop/letterbox/nv12`

---

### Task 5: Constant FPS

**Files:**
- Create: `crates/core/src/pacer.rs`

**Interfaces:**
- Produces:
  - `pub struct FramePacer` — `new(fps: u32, out_w: u32, out_h: u32)`; `fn push(&mut self, frame: Nv12Frame)` (remember the last frame); `fn tick(&mut self, now: Duration) -> Option<(Nv12Frame, Duration)>` — returns a frame and its pts when `now >= next_due`; `fn pts_now(&self) -> Duration` (the pts of the next frame).
  - pts = `index * 1/fps` (not from the clock), so a clock pause creates no gaps in the clip.
  - At most one frame per `tick` call; if `now - next_due > 1 s`, `next_due = now` (skip, no catch-up queue).
  - Until the first `push`, `tick` returns `None`.

- [ ] **Step 1: Tests** — `no_frame_before_first_push`, `emits_at_fps` (fps 30: a tick every 1/30 s for 1 s → 30 frames, pts 0, 33.33 ms, …), `repeats_last_frame_when_no_new` (one push → 30 frames in a second, all identical), `clock_jump_does_not_burst` (after a 3600 s pause, 10 consecutive tick calls with the same now → exactly 1 frame; the next pts = the previous pts + 1/fps).
- [ ] **Step 2: FAIL → Step 3: implement → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): frame pacer`

---

### Task 6: H.264 utilities and the ring buffer

**Files:**
- Create: `crates/core/src/h264.rs`, `crates/core/src/ringbuffer.rs`

**Interfaces:**
- Produces:
  - `pub struct EncodedSample { pub pts: Duration, pub duration: Duration, pub keyframe: bool, pub data: Vec<u8> }` — data in AVCC format (4-byte NAL lengths), without SPS/PPS.
  - `pub struct AvcConfig { pub sps: Vec<u8>, pub pps: Vec<u8>, pub width: u32, pub height: u32 }`
  - `h264::annexb_to_avcc(annexb: &[u8]) -> (Vec<u8>, Option<Vec<u8>>, Option<Vec<u8>>)` — (data without SPS/PPS/AUD, sps, pps). Start codes of 3 and 4 bytes.
  - `pub struct RingBuffer` — `new(window: Duration)`; `push(&mut self, s: EncodedSample)` — samples are grouped into GOPs by keyframes; samples before the first keyframe are dropped; the oldest GOP is removed while the remaining ones cover ≥ `window`; `snapshot(&self) -> Vec<EncodedSample>` (a copy, starts with a keyframe); `clear()`; `len_bytes() -> usize`. `window == 0` → `push` stores nothing.

- [ ] **Step 1: Tests** — `annexb_splits_sps_pps` (a synthetic stream `00 00 00 01 67 .. 00 00 01 68 .. 00 00 00 01 65 ..` → sps starts with 0x67, pps with 0x68, data = `[len32][65 ..]`), `annexb_drops_aud` (NAL type 9), `ring_starts_with_keyframe`, `ring_keeps_at_least_window` (fps 30, GOP 1 s, window 5 s, 20 s of samples → snapshot of 5–6 s, first is a keyframe), `ring_zero_window_stores_nothing`, `ring_drops_leading_non_key`.
- [ ] **Step 2: FAIL → Step 3: implement → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): h264 utils and ring buffer`

---

### Task 7: Fragmented MP4 writer

**Files:**
- Create: `crates/core/src/fmp4.rs`

**Interfaces:**
- Consumes: `EncodedSample`, `AvcConfig` (Task 6).
- Produces: `pub struct Fmp4Writer<W: Write>` — `new(out: W, cfg: &AvcConfig, timescale: u32) -> io::Result<Self>` writes `ftyp` (major `isom`, brands `isom iso6 avc1 mp41`) + `moov` (mvhd, trak/tkhd/mdia/mdhd/hdlr `vide`/minf/vmhd/dinf/stbl with `avc1`+`avcC` and empty tables, `mvex/trex`); `write_sample(&mut self, s: &EncodedSample) -> io::Result<()>` — accumulates samples, and at every keyframe (except the first) flushes a fragment `moof`(mfhd, traf: tfhd with default-base-is-moof, tfdt, trun with durations/sizes/sync flags) + `mdat` and does `flush`; `finish(self) -> io::Result<W>` — flushes the remainder. The samples' pts are rebased so that the first sample = 0. timescale = 90000.

A minimal box parser of our own for the tests lives in a `#[cfg(test)]` module (walking `size/type`).

- [ ] **Step 1: Tests** — `init_segment_structure` (the top-level boxes start `ftyp, moov`; moov has `mvex`, `avc1`, `avcC` with our sps/pps), `fragments_per_gop` (3 GOPs of 30 samples → 3 `moof/mdat` pairs), `trun_totals` (the sum of sizes in trun = the mdat payload size; the sum of durations = 3 s in timescale 90000), `rebases_pts` (the first tfdt = 0 if the first sample has pts=17 s), `truncated_file_keeps_complete_fragments` (cutting the bytes after the 2nd fragment → the parser sees 2 whole fragments; documents crash resilience).
- [ ] **Step 2: FAIL → Step 3: implement → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): fragmented mp4 writer`

---

### Task 8: Recording state machine

**Files:**
- Create: `crates/core/src/recorder.rs`

**Interfaces:**
- Consumes: `Notice` (Task 2).
- Produces:
  - `pub enum RecState { NoTarget, Ready, Recording, Tail { until: Duration } }` — `Ready` = the target is bound (buffering runs if N>0).
  - `pub enum Input { TargetFound, TargetLost, StartPressed { now: Duration }, StopPressed { now: Duration }, SampleWritten { pts: Duration }, NextPresetPressed, ResizeSettled, Minimized(bool) }`
  - `pub enum NoticeKind { PresetFound, SwitchBlocked, Minimized, WindowClosed, ResizeRestart }` — the state machine does not know names; the engine turns a `NoticeKind` into a `Notice`, filling in the active preset's name.
  - `pub enum Output { StartPipeline, StopPipeline, RestartPipeline, BeginFile, EndFile, RetrySearch, SwitchToNextPreset, Notify(NoticeKind) }`
  - `pub struct Recorder` — `new(pre_roll: Duration, post_roll: Duration)`; `state(&self) -> RecState`; `handle(&mut self, i: Input) -> Vec<Output>`.

Transition table (anything not in the table is ignored with no output):
| State | Input | Output | New state |
|---|---|---|---|
| NoTarget | TargetFound | `StartPipeline` if N>0, `Notify(PresetFound)` | Ready |
| NoTarget | StartPressed | `RetrySearch` | NoTarget (on success the engine sends TargetFound, then repeats StartPressed) |
| Ready | StartPressed | `StartPipeline` if N=0, `BeginFile` | Recording |
| Ready | ResizeSettled | `RestartPipeline` if N>0, `Notify(ResizeRestart)` | Ready |
| Recording | StopPressed{now} | — if M=0 then `EndFile` (+`StopPipeline` if N=0) | Tail{now+M} or Ready |
| Tail{until} | SampleWritten{pts≥until} | `EndFile` (+`StopPipeline` if N=0); if a ResizeSettled was deferred — `RestartPipeline`+`Notify(ResizeRestart)` | Ready |
| Recording/Tail | ResizeSettled | remember "deferred" | unchanged |
| Recording/Tail | NextPresetPressed | `Notify(SwitchBlocked)` | unchanged |
| Ready/NoTarget | NextPresetPressed | `StopPipeline` (if running), `SwitchToNextPreset` | NoTarget |
| any | TargetLost | `EndFile` if Recording/Tail; `StopPipeline` if running; `Notify(WindowClosed)` | NoTarget |
| Ready/Recording/Tail | Minimized(true) | `Notify(Minimized)` | unchanged |

- [ ] **Step 1: Tests** — one test per table row, plus: `double_start_ignored`, `stop_when_ready_ignored`, `start_during_tail_ignored`, `zero_pre_roll_no_pipeline_until_start`, `zero_post_roll_ends_immediately`, `resize_during_recording_deferred_until_end`.
- [ ] **Step 2: FAIL → Step 3: implement → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): recorder state machine`

---

### Task 9: OS traits, fakes and the engine

**Files:**
- Modify: `crates/core/src/platform.rs`
- Create: `crates/core/src/engine.rs`, `crates/core/src/fakes.rs`, `crates/core/tests/engine.rs`

**Interfaces:**
- Consumes: everything from Tasks 2–8.
- Produces (in `platform.rs`):
  - `pub enum CaptureTarget { Window(WindowId), Monitor { device_name: String }, Region { device_name: String, rect: Rect } }`
  - `pub enum CaptureEvent { Frame(BgraFrame), Closed }`
  - `pub trait CaptureSource: Send { fn start(&mut self, target: &CaptureTarget, cursor: bool, sink: Box<dyn FnMut(CaptureEvent) + Send>) -> anyhow::Result<()>; fn stop(&mut self); }`
  - `pub struct EncoderParams { pub width: u32, pub height: u32, pub fps: u32, pub bitrate: u32, pub keyframe_interval: Duration }`
  - `pub trait VideoEncoder: Send { fn encode(&mut self, f: &Nv12Frame, pts: Duration) -> anyhow::Result<Vec<EncodedSample>>; fn config(&self) -> Option<AvcConfig>; }` — `config()` is available no later than the first returned sample.
  - `pub struct MonitorInfo { pub device_name: String, pub width: u32, pub height: u32, pub x: i32, pub y: i32 }`
  - `pub trait WindowSystem: Send + Sync { fn list_windows(&self) -> Vec<WindowInfo>; fn is_alive(&self, id: WindowId) -> bool; fn is_minimized(&self, id: WindowId) -> bool; fn monitors(&self) -> Vec<MonitorInfo>; }`
  - `pub trait Notifier: Send + Sync { fn notify(&self, n: &Notice); }`
  - `pub trait FileSink { fn create(&self, path: &Path) -> io::Result<Box<dyn Write + Send>>; }` (the real one uses `std::fs` and creates the folder).
- Produces (in `engine.rs`):
  - `pub enum Command { Start, Stop, NextPreset, SettingsChanged(Settings), WindowsChanged, Capture(CaptureEvent), Shutdown }`
  - `pub struct EngineDeps { pub capture: Box<dyn Fn() -> Box<dyn CaptureSource> + Send>, pub encoder: Box<dyn Fn(&EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>> + Send>, pub windows: Arc<dyn WindowSystem>, pub notifier: Arc<dyn Notifier>, pub files: Box<dyn FileSink + Send>, pub now_local: Box<dyn Fn() -> chrono::NaiveDateTime + Send>, pub on_state: Box<dyn Fn(RecState) + Send>, pub on_settings: Box<dyn Fn(&Settings) + Send> }` — `on_state` is called on every state change (tray), `on_settings` when the engine itself changes the settings (switching the active preset), so the app can save them.
  - `pub struct Engine` — `new(deps, settings, tx: Sender<Command>) -> Self` (tx is needed so the capture callback can send `Command::Capture`); `handle(&mut self, c: Command, now: Duration)`; `tick(&mut self, now: Duration)`; `state(&self) -> RecState`.
  - `pub fn spawn_engine(deps, settings) -> (Sender<Command>, JoinHandle<()>)` — a thread: `recv_timeout(1/fps)` → `handle`, then `tick(Instant-based now)`.

Engine behavior that does not follow from the state machine:
- Preset activation: Window → `match_window` over `list_windows()`; Monitor/Region → find a monitor with the same `device_name` and size, otherwise `Notice::MonitorChanged`. No active preset → `Notice::NoPresets` on Start.
- Pipeline: capture → `Command::Capture(Frame)` → (Region: `crop`) → on the first frame `output_size` is fixed and the encoder is created → `letterbox_to_nv12` → `pacer.push`; in `tick` a frame from the pacer → `encode` → each sample goes into the `RingBuffer` and, if a file is open, into the `Fmp4Writer` → `Input::SampleWritten`.
- `BeginFile`: path = `unique_path(output_dir, file_name(preset, now_local()))`; the writer gets the buffer's `snapshot()`, then live samples. A create/write error → `Notice::SaveFailed(e)`, close the file, the state machine → Ready (through an `EndFile` equivalent), the buffer keeps running.
- `EndFile` → `finish()`, `Notice::Saved(path)`.
- Size change: if the source size differs from the fixed one and holds for 2 s → `Input::ResizeSettled`.
- Minimized: in `tick`, about every 250 ms `is_minimized` for Window; a false→true transition → `Input::Minimized(true)`.
- Closing: `CaptureEvent::Closed` or `!is_alive` → `Input::TargetLost`.
- `WindowsChanged` (from WinEvent): if `NoTarget` and the preset is Window → repeat the lookup; `Unique` → `TargetFound`. In other states ignore it (a title change of the bound window does nothing).
- `NextPreset` → `settings.next_preset_id()`, `Notice::PresetSwitched`, save the settings, activate the new one.
- `SettingsChanged`: allowed only outside a recording (the UI blocks it); recreates the pipeline and activates the preset again.

- [ ] **Step 1: Fakes in `fakes.rs`** — `FakeWindows` (a mutable window list, minimized/alive flags), `FakeCapture` (stores the sink, the test itself sends frames through `Engine::handle(Command::Capture(..))`), `FakeEncoder` (each frame → a sample, a keyframe every fps frames, a fixed AvcConfig), `RecordingNotifier` (Vec<Notice>), `MemFiles` (HashMap<PathBuf, Arc<Mutex<Vec<u8>>>>, an "error" mode).

- [ ] **Step 2: Scenario tests in `tests/engine.rs`** (fps 10, time advances by `tick` calls)
  - `preroll_included`: N=5, M=2; 20 s of frames, Start, 3 s, Stop, 3 s → one file; the total duration by parsing ≈ 5..6 + 3 + 2 s; Notice::Saved.
  - `tail_continues_after_stop`: the file is not closed before M elapses.
  - `zero_preroll_no_capture_until_start`: N=0 → `FakeCapture` is not started until Start; after saving it is stopped again.
  - `ambiguous_window_not_bound`: two matching windows → Notice::PresetNotFound; Start → PresetNotFound again, no file.
  - `late_window_binds_via_windows_changed`: no window → then one appears, `WindowsChanged` → Notice::PresetFound, the buffer runs.
  - `title_change_after_bind_ignored` (Review Focus 1): after binding change the title in FakeWindows + `WindowsChanged` → no notifications, state Ready, recording works.
  - `window_closed_during_recording_saves`: Closed in the middle of a recording → the file is saved, Notice::WindowClosed and Saved, state NoTarget.
  - `next_preset_blocked_while_recording`.
  - `resize_restarts_buffer_when_ready`: frames of another size for 2 s → Notice::ResizeRestart, the next file in the new size.
  - `save_failure_reported` (Review Focus 3): MemFiles in error mode → Notice::SaveFailed, state Ready, the next Start with files fixed works.
  - `region_crops`: a Region preset → the frames passed to the encoder have the rect's size.
- [ ] **Step 3: FAIL → Step 4: implement `engine.rs` → Step 5: `cargo test -p sr-core --features fakes` PASS**
- [ ] **Step 6: Commit** — `feat(core): engine with fakes and scenario tests`

---

### Task 10: Windows — windows, monitors, window events

**Files:**
- Create: `crates/win/src/windows_list.rs`, `crates/win/src/monitors.rs`, `crates/win/src/win_events.rs`, `crates/win/examples/test_window.rs` (a helper: creates a window with the title from an argument, lives until closed/killed)
- Test: `crates/win/tests/windows_list.rs`

**Interfaces:**
- Produces:
  - `pub struct WinWindowSystem;` implements `WindowSystem`. `list_windows`: `EnumWindows`; visible, not cloaked (`DwmGetWindowAttribute(DWMWA_CLOAKED)`), without `WS_EX_TOOLWINDOW`, with a non-empty title, without an owner; the exe is `QueryFullProcessImageNameW` → the file name; windows of our own process are excluded. `is_minimized` = `IsIconic`; `is_alive` = `IsWindow`. `monitors`: `EnumDisplayMonitors` + `GetMonitorInfoW` (`szDevice`, physical pixels; the process is Per-Monitor-V2 DPI aware).
  - `pub fn watch_windows(on_change: impl Fn() + Send + 'static) -> WatchHandle` — a separate thread with a message loop, `SetWinEventHook(EVENT_OBJECT_SHOW..EVENT_OBJECT_NAMECHANGE, WINEVENT_OUTOFCONTEXT)` only for `OBJID_WINDOW`/`CHILDID_SELF`; `on_change` calls are thinned to one per 300 ms. `Drop` of `WatchHandle` removes the hook and ends the thread.

- [ ] **Step 1: Tests** — `finds_own_test_window`: the test creates, in a separate helper process (`examples/test_window.rs`, run through `cargo run --example`), a window titled `sr-test-<uuid>`; `list_windows()` contains it with the exe `test_window.exe`; `match_window("test_window.exe", "<uuid>")` → Unique. `watch_fires_on_new_window`: launching the helper after `watch_windows` → the callback is called within 2 s. `monitors_nonempty`: at least one monitor with a non-zero size.
- [ ] **Step 2: FAIL → Step 3: implement → Step 4: `cargo test -p sr-win --test windows_list` PASS**
- [ ] **Step 5: Commit** — `feat(win): window list, monitors, window events`

---

### Task 11: Windows — capture (WGC)

**Files:**
- Create: `crates/win/src/capture.rs`
- Test: `crates/win/tests/capture.rs`

**Interfaces:**
- Consumes: `CaptureSource`, `CaptureTarget`, `CaptureEvent`, `BgraFrame`.
- Produces: `pub struct WgcCapture` implements `CaptureSource` on the `windows-capture` crate (pin the latest 1.x in Cargo.toml and adapt to its `Settings::new`). BGRA8 color; the cursor by flag; the border is `WithoutBorder`, on a start error retry with `Default`; frames without padding are copied into a `BgraFrame`; `on_closed` → `CaptureEvent::Closed`. Monitor/Region — monitor capture by `device_name` (the engine does the cropping). `stop()` stops the capture and waits for the thread.

- [ ] **Step 1: Tests** — `captures_test_window_frame` (the helper from Task 10, Window capture: the first frame within ≤2 s, the size ≈ the window's client area ± border), `captures_primary_monitor` (the size = the monitor's size), `closed_event_on_window_close` (killing the helper → `Closed` within ≤2 s), `stop_is_clean` (start/stop 5 times in a row with no hangs).
- [ ] **Step 2: FAIL → Step 3: implement → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(win): WGC capture`

---

### Task 12: Windows — Media Foundation encoder

**Files:**
- Create: `crates/win/src/encoder.rs`
- Test: `crates/win/tests/encoder.rs`

**Interfaces:**
- Consumes: `VideoEncoder`, `EncoderParams`, `Nv12Frame`, `EncodedSample`, `AvcConfig`, `h264::annexb_to_avcc`.
- Produces: `pub fn create_encoder(p: &EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>>` — first `MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, NV12 → H264)`; the hardware MFT is asynchronous — unlock it with `MF_TRANSFORM_ASYNC_UNLOCK`, serve `METransformNeedInput`/`METransformHaveOutput` synchronously inside `encode` (through `IMFMediaEventGenerator::GetEvent`). If creation/configuration fails, the software `CLSID_MSH264EncoderMFT` (synchronous). Settings through `ICodecAPI`: CBR/`eAVEncCommonRateControlMode_CBR`, `CODECAPI_AVEncMPVGOPSize = fps*keyframe_interval`, low latency, B-frames 0, High profile (fallback Main). The output is Annex B → `annexb_to_avcc`; SPS/PPS come from the first keyframe or `MF_MT_MPEG_SEQUENCE_HEADER`. `pub fn encoder_kind(&self) -> &'static str` ("hardware"/"software") — for the log. `MFStartup` once per process.

- [ ] **Step 1: Tests** — `encodes_synthetic_frames` (1280×720, 30 fps, 90 gradient frames → ≥85 samples, the first is a keyframe, a keyframe about every 30, `config()` is Some, sps[0]&0x1f==7), `pts_monotonic`, `software_fallback_works` (forced through `create_software_encoder` — the same set of checks), `odd_free_sizes` (64×64 and 3840×2160 can be created).
- [ ] **Step 2: FAIL → Step 3: implement → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(win): media foundation h264 encoder`

---

### Task 13: Windows — notifications and an end-to-end manual check

**Files:**
- Create: `crates/win/src/notify.rs`, `crates/win/examples/smoke.rs`

**Interfaces:**
- Produces: `pub struct ToastNotifier { app_id: String }` implements `Notifier` through `tauri-winrt-notification`; for `Notice::Saved(path)` the activation handler launches `explorer.exe /select,"<path>"`. Before installation (no AppUserModelID) use `POWERSHELL_APP_ID` from the crate.
- `examples/smoke.rs`: arguments `--exe <name> --title <part> --pre 5 --post 3 --record 4 --out <dir>`; it assembles a real `Engine` with `WgcCapture`/`create_encoder`/`WinWindowSystem`/`ToastNotifier`, waits `pre` s, sends Start, after `record` s sends Stop, waits for the save and prints the path.

- [ ] **Step 1: Run the smoke example** on a Notepad window: `cargo run -p sr-win --example smoke -- --exe notepad.exe --title "" --pre 5 --post 3 --record 4 --out %TEMP%\sr`
Expected: a toast "Recording saved: …", a file of ~12 s that opens in "Movies & TV" and in Edge; clicking the toast opens File Explorer with the file selected.
- [ ] **Step 2: Repeat, minimizing Notepad during the recording** → a toast "The window is minimized…", the clip holds the last frame.
- [ ] **Step 3: Commit** — `feat(win): toast notifier and smoke example`

---

### Task 14: Tauri app — tray, hotkeys, startup

**Files:**
- Create: `app/src-tauri/Cargo.toml`, `app/src-tauri/tauri.conf.json`, `app/src-tauri/build.rs`, `app/src-tauri/src/{main,state,tray,hotkeys}.rs`, `app/ui/index.html` (a stub)
- Install: `cargo install tauri-cli --version "^2" --locked`

**Interfaces:**
- Consumes: `spawn_engine`, `Command`, `Settings`, the `sr-win` implementations, `watch_windows`.
- Produces:
  - `state::AppState { tx: Sender<Command>, settings: Mutex<Settings>, settings_path: PathBuf, recording: Arc<AtomicBool> }` (Tauri managed state).
  - `hotkeys::apply(app: &AppHandle, h: &Hotkeys) -> Result<(), Vec<String>>` — removes the old ones, registers the new ones; returns the hotkey strings that could not be registered.
  - `tray::rebuild(app: &AppHandle, s: &Settings, recording: bool)` — the menu: a status header ("Buffering" / "Recording" / "Window not found"), radio items for the presets (the active one is checked; disabled during a recording), "Start recording", "Stop recording", "Settings…", "Open recordings folder", "Exit".

Behavior:
- The main window is hidden, `skipTaskbar`; the app lives in the tray; closing the settings window hides it.
- `single-instance`: a second launch opens the first one's settings window.
- The `autostart` plugin is switched on/off by `settings.autostart`.
- The engine reports a state change through a callback → `tray::rebuild`.
- A taken hotkey → a notification at startup and a message in the settings window (Task 15).
- The process is Per-Monitor-V2 DPI aware (the Tauri manifest does this by default — verify).

- [ ] **Step 1: `cargo tauri dev` from `app/`** → a tray icon, the menu opens; with a preset added by hand to settings.json (Notepad), the hotkeys `Ctrl+Shift+F9/F10` record a file with a toast; `Ctrl+Shift+F11` switches the preset with a toast; a second launch of the exe does not create a second icon.
- [ ] **Step 2: Commit** — `feat(app): tray app with hotkeys`

---

### Task 15: Settings window and region picker

**Files:**
- Create: `app/src-tauri/src/commands.rs`, `app/ui/{index.html,settings.js,styles.css,region.html,region.js}`

**Interfaces:**
- Produces (Tauri commands):
  - `get_settings() -> Settings`; `save_settings(s: Settings) -> Result<Vec<String>, String>` (validation → saving → `SettingsChanged` → `hotkeys::apply`; returns the taken hotkeys; refused while a recording is running: `"Settings cannot be changed during a recording"`).
  - `list_windows() -> Vec<WindowInfo>` (+ `suggest_title_part` for each); `list_monitors() -> Vec<MonitorInfo>`.
  - `pick_region(device_name: String) -> Option<Rect>` — opens a transparent borderless window over the whole monitor (`region.html`), the user drags a rectangle with the mouse, Enter/mouse release confirms, Esc cancels; the coordinates are in the monitor's physical pixels.
  - `pick_folder() -> Option<PathBuf>` (the dialog plugin).
  - `memory_estimate(fps: u32, pre_secs: u32) -> u64` — for the largest monitor.

The screen (plain HTML, no framework):
```
┌ Screen Record — settings ──────────────────────────┐
│ Presets                      [+ Window][+ Region][+ Monitor] │
│ ● Browser — project  window: chrome.exe / "project"  [Edit][Del] │
│ ○ Monitor 1          monitor: DISPLAY1 2560×1440    [Edit][Del] │
│ Pre-roll: [60] s   post-roll: [60] s   (~45 MB of memory)     │
│ Frames per second: [30]  [x] Record the cursor                │
│ Folder: C:\Users\…\Videos\ScreenRecord   [Browse…]           │
│ Hotkeys: start [Ctrl+Shift+F9] stop [Ctrl+Shift+F10]         │
│         next preset [Ctrl+Shift+F11]   ⚠ taken by another program │
│ [x] Start with Windows                            [Save]     │
└──────────────────────────────────────────────────────────────┘
```
- "+ Window": a list of open windows (program + title) → choose → the fields "Preset name", "Program" (read-only), "Title part" (filled with `suggest_title_part`, editable) + a live hint "Windows matching now: N" (through `list_windows` + `match_window` on the Rust side — add a command `count_matches(exe, title) -> usize`).
- A hotkey field: focus → "Press a combination…", the next press with a modifier is recorded in the plugin's format.
- Validation (`SettingsError` errors) is shown under the fields; during a recording the "Save" button is inactive.

- [ ] **Step 1: Manual check through `cargo tauri dev`**: create a window preset for two Chrome windows with different profiles — the hint shows 2, after narrowing the title — 1; create a region preset, select a rectangle, record — the clip has exactly that region; a monitor preset records the whole monitor; take `Ctrl+Shift+F9` with another program → a warning; change N to 300 → the memory estimate updated.
- [ ] **Step 2: Commit** — `feat(app): settings window and region picker`

---

### Task 16: Installer and acceptance check

**Files:**
- Modify: `app/src-tauri/tauri.conf.json` (bundle: `nsis`, icons, `identifier: "com.screenrecord.app"`, productName `Screen Record`)
- Create: `docs/acceptance.md` (the checklist below with result marks)

- [ ] **Step 1: `cargo tauri build`** → `app/src-tauri/target/release/bundle/nsis/*-setup.exe`. Install, launch from the Start menu; toasts are shown under the name "Screen Record" (the installer's AppUserModelID).
- [ ] **Step 2: Acceptance against the spec** (write the outcome into `docs/acceptance.md`):
  - a window covered by another window is recorded normally;
  - a minimized one — a toast, the last frame;
  - closed during a recording — the file is saved, a toast; open the window again — a "found the window" toast;
  - a resize outside a recording — a toast, the next clip in the new size without padding; a resize during a recording — padding;
  - a window moving to another monitor (if there is a second one) — recording continues;
  - browser: switching tabs does not affect the binding;
  - N=0 — Task Manager shows no idle load; N=60 — note the idle CPU on a static window in the report;
  - the clip opens in "Movies & TV" and Edge; an abnormal process termination in the middle of a recording — the file opens;
  - autostart, a second instance, switching the preset by hotkey and from the tray, switching forbidden during a recording.
- [ ] **Step 3: Commit** — `chore: installer and acceptance checklist`
