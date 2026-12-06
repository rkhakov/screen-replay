# Window Picker Previews Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the text list in the "Window" preset editor with a scrollable grid of cards showing a snapshot, icon, exe and title of each open window.

**Architecture:** sr-win gains a `thumbnail` module: `PrintWindow(PW_RENDERFULLCONTENT)` → GDI HALFTONE downscale → PNG bytes, plus the window icon as PNG. The app exposes one async command `window_thumbnail(id)` returning data-URLs. The settings UI renders cards at once from `list_windows` and lazily fills snapshots with limited concurrency.

**Tech Stack:** Rust, `windows` 0.101 (GDI), `png` crate, `base64` crate, Tauri 2, plain HTML/CSS/JS.

**Spec:** `docs/superpowers/specs/2026-12-06-window-picker-previews-design.md`

## Global Constraints

- Every user-visible text is in Russian.
- Snapshots are never written to disk, log or settings.json. They live only in the settings page's memory.
- Taking snapshots must not freeze the settings window. The Rust work runs off the async runtime (`tauri::async_runtime::spawn_blocking`). The UI keeps at most 3 snapshot requests in flight.
- A window that cannot be snapshotted is still selectable. In that case:
  - minimized → large icon + "Minimized";
  - failed or all-black → large icon only.
- Thumbnails fit in 320×200 physical pixels, aspect ratio preserved. Icons are 32×32.
- No external network assets. Icons are inline SVG. Keep the existing CSP and the `core:default` capability.
- Engine, capture, encoder and muxer code are untouched.
- Must stay clean: `cargo test --workspace`, `cargo fmt --all`, `cargo clippy --workspace --all-targets` with no warnings.
- Commit on `feat/screen-record`. Never push.

## Review Focus

- A window that closes between listing and snapshot → `None`/null, card keeps its icon placeholder, no error toast.
- Snapshot of a GPU-rendered window that comes back black → treated as "no snapshot".
- Invisible DWM resize borders: crop to `DWMWA_EXTENDED_FRAME_BOUNDS` so thumbnails have no transparent/black margin.
- Refresh pressed while snapshots are still loading → late results of the old generation are ignored.
- 30+ windows → the grid scrolls inside its own fixed-height area; the dialog does not grow.

---

### Task 1: Window snapshots in sr-win + `window_thumbnail` command

**Files:**
- Create: `crates/win/src/thumbnail.rs`, `crates/win/tests/thumbnail.rs`
- Modify: `crates/win/src/lib.rs` (export), `crates/win/Cargo.toml` (`png`; add `Win32_Storage_Xps` only if `PrintWindow` needs it in windows 0.101), `app/src-tauri/Cargo.toml` (`base64`), `app/src-tauri/src/commands.rs`, `app/src-tauri/src/main.rs` (register command)

**Interfaces:**
- Produces (sr-win):
  - `pub struct WindowThumbnail { pub image_png: Option<Vec<u8>>, pub icon_png: Option<Vec<u8>>, pub minimized: bool }`
  - `pub fn window_thumbnail(id: WindowId) -> Option<WindowThumbnail>` — `None` if the window no longer exists. A minimized window gets `image_png: None` and `minimized: true`. A failed or all-black snapshot gets `image_png: None`.
  - Pure helpers, `pub(crate)` or `pub` as tests need:
    - `fit_size(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32)`: never upscales; each side ≥ 1.
    - `is_all_black(bgra: &[u8]) -> bool`: RGB all ≤ 8.
    - `bgra_to_png(bgra: &[u8], w: u32, h: u32) -> anyhow::Result<Vec<u8>>`: swaps to RGBA. Thumbnail alpha is forced to 255; the icon keeps its alpha.
- Produces (app):
  - `#[tauri::command] async fn window_thumbnail(id: isize) -> Option<ThumbnailEntry>`
  - `#[derive(Serialize)] struct ThumbnailEntry { image: Option<String>, icon: Option<String>, minimized: bool }`
  - Strings are `data:image/png;base64,…`.
  - The work runs in `tauri::async_runtime::spawn_blocking`. A join error → `None`.
  - `list_windows` stays unchanged. `WindowEntry` already carries `id` via the flattened `WindowInfo`; check that it serializes as a number the UI can pass back.

- [ ] **Step 1: unit tests in `thumbnail.rs`.** Assert these values:
  - `fit_size(1920,1080,320,200) == (320,180)`
  - `fit_size(1000,2000,320,200) == (100,200)`
  - `fit_size(100,50,320,200) == (100,50)` (no upscale)
  - `fit_size(5000,1,320,200) == (320,1)`
  - `is_all_black(&[0,0,0,255, 8,8,8,255])`
  - `!is_all_black(&[0,0,40,255])`
  - `bgra_to_png` on 2×1 `[255,0,0,0, 0,0,255,0]` decodes (via `png` crate decoder) to RGBA `[0,0,255,255, 255,0,0,255]`.
- [ ] **Step 2:** Run `cargo test -p sr-win --lib thumbnail` and capture the expected RED (missing functions).
- [ ] **Step 3: implement the helpers, then `window_thumbnail`.**
  - Window gone (`IsWindow` false) → `None`.
  - Icon: in order, `WM_GETICON` with `ICON_BIG`/`ICON_SMALL2`/`ICON_SMALL` via `SendMessageTimeoutW` (`SMTO_ABORTIFHUNG`, 100 ms), then `GetClassLongPtrW(GCLP_HICON)`. Draw it with `DrawIconEx` into a 32×32 32bpp top-down DIB section and encode it. No icon → `None`.
  - Minimized (`IsIconic`) → no snapshot.
  - Otherwise:
    1. `PrintWindow(hwnd, memdc, PW_RENDERFULLCONTENT)` (value 2) into a DIB sized to `GetWindowRect`.
    2. Crop to `DWMWA_EXTENDED_FRAME_BOUNDS` relative to that rect.
    3. `StretchBlt` with `SetStretchBltMode(HALFTONE)` into a `fit_size(…,320,200)` DIB.
    4. Read the pixels and apply `is_all_black`.
  - Every GDI object is released on all paths. A `PrintWindow` failure → no snapshot.
- [ ] **Step 4: integration test `crates/win/tests/thumbnail.rs`.**
  - Spawn the existing test helper window (`common::Helper::spawn(title)`) and find it with `common::find_titled`.
  - Assert that `window_thumbnail(id)` is `Some` and `minimized == false`.
  - If `image_png` is `Some`, it decodes to width ≤ 320 and height ≤ 200.
  - `window_thumbnail(WindowId(0x7fff_fff0))` returns `None`.
- [ ] **Step 5: app command.** Add `window_thumbnail` to `commands.rs` and register it in `main.rs`. Add a unit test that `ThumbnailEntry` serializes with keys `image`, `icon`, `minimized`. Add a helper `png_data_url(&[u8]) -> String`, tested with a prefix assertion.
- [ ] **Step 6:** Run `cargo test --workspace`, `cargo fmt --all` and `cargo clippy --workspace --all-targets`. Everything is green, with no warnings.
- [ ] **Step 7:** Commit `feat: window snapshots and icons for the window picker`.

### Task 2: Card grid in the preset editor

**Files:**
- Modify: `app/ui/index.html` (the `#ed-window-list` element), `app/ui/styles.css` (replace the `.window-list` rules), `app/ui/settings/presets.js` (`loadWindowList` and the refresh handler)

**Interfaces:**
- Consumes:
  - `invoke('list_windows')` → `[{id, exe_name, title, suggested_title}]`
  - `invoke('window_thumbnail', {id})` → `{image, icon, minimized} | null`

- [ ] **Step 1: the grid.** `#ed-window-list` becomes a grid of cards inside a fixed-height scroll area of about three card rows. The dialog must not grow with the window count. Each card has:
  - a 16:10 preview box with an `object-fit: contain` image;
  - a row with the 16 px icon, the exe name, and the title on one line with ellipsis;
  - `title="exe — title"`.

  Cards are `role="option"` in a `role="listbox"` container, focusable. Click, Enter and Space choose the window exactly as the current `choose()` does. The selected card is highlighted with the accent colour. The empty state "No open windows" stays. Columns fill the dialog width; the implementer picks the card min-width (about 170–200 px).
- [ ] **Step 2: lazy loading.**
  - Cards render immediately with a generic SVG placeholder in the preview box.
  - Snapshots are then fetched with at most 3 in flight, in list order.
  - Each `loadWindowList` call bumps a generation counter. Results from an older generation are dropped. "Refresh" calls `loadWindowList`.
- [ ] **Step 3: result display.**
  - `image` → show it.
  - Otherwise show `icon` large (48 px), or the placeholder if there is no icon.
  - `minimized` → caption "Minimized" under the large icon.
  - `null` (window gone) → keep the placeholder.
  - The small row icon uses `icon` when present.
- [ ] **Step 4: styling.** Both themes look right: use existing CSS variables only. Hover and focus-visible states follow the Windows 11 style already in `styles.css`. Animations respect `prefers-reduced-motion`.
- [ ] **Step 5: verify in the real app.**
  1. Build a debug app (`cargo build -p screen-record`).
  2. Run it with a temporary `APPDATA`/settings location, never the user's real settings.json. Do not touch any running release `screen-record.exe`.
  3. Open the editor for "+ Window" with several windows open, including one minimized, in light and dark themes, and take screenshots.
  4. Save the screenshots to `.superpowers/sdd/2026-12-06-window-picker-previews/screens/`.
- [ ] **Step 6:** Commit `feat: window picker shows snapshots as a card grid`.
