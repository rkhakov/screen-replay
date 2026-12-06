# English-first Project and App Localization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Screen Replay app speaks English by default and Russian on demand, with a Language setting. The repo's docs are in English, with a new README.

**Architecture:** One flat string map per language lives in `locales/*.json` at the repo root. `sr_core::i18n` embeds the maps and resolves keys for Rust code. The UI gets the active map through a `get_strings` command and fills `data-i18n` attributes plus `t()` calls. A Language setting (`system|en|ru`) switches everything live, like the theme.

**Tech Stack:** Rust (serde_json, std `RwLock`/`OnceLock`), `windows` 0.101 (`GetUserDefaultUILanguage`), Tauri 2, plain HTML/JS.

**Spec:** `docs/superpowers/specs/2026-12-06-english-and-localization-design.md`

## Global Constraints

- English is the source of truth.
  - Every key exists in both `locales/en.json` and `locales/ru.json`, with the same `{placeholder}` names; a test enforces this.
  - The Russian texts are the existing Russian texts, kept verbatim where they exist.
- Lookup falls back from the current language to English, then to the key itself. It never panics.
- `Settings.language`: serde default `"system"`; values serialize as `system|en|ru`. Old settings.json files load unchanged.
- System language means Russian when the primary language of `GetUserDefaultUILanguage()` is `0x19` (LANG_RUSSIAN), otherwise English.
- A language change applies live, with no restart: tray menu, tooltip, open pages, and later notifications. It is saved through the same channel as the theme (`save_ui_settings`), so it works during recording.
- Natural, short English in Windows 11 style: sentence case and no trailing periods on labels. The app name is "Screen Replay".
- No external network assets; keep the existing CSP and the `core:default` capability.
- Engine logic, capture, encoder and muxer behaviour are untouched; only their user-visible strings change.
- Must stay clean: `cargo test --workspace`, `cargo fmt --all`, `cargo clippy --workspace --all-targets` with no warnings.
- Commit on `feat/screen-record` and stage only your own files (`git add <paths>`, never `-A`). Never push.
- Never touch the user's real `%APPDATA%\ScreenRecord` or kill their running `target\release\screen-record.exe`. Manual runs use an isolated debug build: `APPDATA` in your scratchpad and a separate `TAURI_CONFIG` identifier.

## Review Focus

- A key missing in ru.json, or a typo in a key used from JS, shows the English text or the key, never an empty label or a JS exception.
- Switching the language while recording changes the tray and pages and does not touch recording settings.
- An old settings.json without `language` loads as System.
- Placeholders: `{name}`, `{n}` and `{path}` are substituted in both languages; a value that itself contains `{x}` is not re-substituted.
- Notification texts built from user data, such as preset names with quotes, still read correctly in both languages.

---

### Task 1: i18n core, locale files, Rust-side strings

**Files:**
- Create:
  - `locales/en.json` and `locales/ru.json`;
  - `crates/core/src/i18n.rs`.
- Modify:
  - `crates/core/src/lib.rs`;
  - `crates/core/src/notices.rs`;
  - `crates/core/src/settings.rs` (add `Language`; translate Russian validation messages if any);
  - `crates/core/src/naming.rs` and `matcher.rs` if they hold user-visible Russian;
  - `crates/core/tests/engine.rs`;
  - `crates/win/src/` (new `ui_language_is_russian()` in an existing suitable module, e.g. `display.rs`, exported);
  - every Rust file in `app/src-tauri/src/` that has a Russian user-visible string: `commands.rs`, `tray.rs`, `indicator.rs`, `indication.rs`, `hotkeys.rs`, `state.rs`, `main.rs`;
  - `crates/win/examples/smoke.rs` (just English text there; no i18n needed).

**Interfaces (produced):**
- `sr_core::i18n`:
  - `#[derive(Clone, Copy, PartialEq, Eq, Debug)] pub enum Lang { En, Ru }`
  - `pub fn set_lang(lang: Lang)`
  - `pub fn lang() -> Lang` (process-wide, default `En`)
  - `pub fn tr(key: &str) -> String`
  - `pub fn tr_args(key: &str, args: &[(&str, &str)]) -> String`: single pass, replaces `{name}`; text inserted from a value is never scanned again.
  - `pub fn strings(lang: Lang) -> BTreeMap<String, String>`: the full map for `lang`, with English filled in for missing keys. Task 2 sends it to the UI.
  - `pub fn lang_code(lang: Lang) -> &'static str` (`"en"`/`"ru"`)
  - Maps are embedded with `include_str!("../../../locales/en.json")` and parsed once with `OnceLock`.
- `sr_core::settings`:
  - `#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)] #[serde(rename_all = "snake_case")] pub enum Language { #[default] System, En, Ru }`
  - `Settings.language: Language` with `#[serde(default)]`
- `sr_win::ui_language_is_russian() -> bool`
- App: `pub fn resolve_lang(l: Language) -> Lang` (in `app/src-tauri/src/state.rs` or a small new `i18n_glue` in `main.rs`). Call it at startup, then `set_lang`.
- Key naming: dotted by area (`notice.*`, `tray.*`, `error.*`, `dialog.*`). Task 2 adds `ui.*` keys to the same files.

- [ ] **Step 1: tests first.**
  - `crates/core/src/i18n.rs` unit tests:
    - `en_and_ru_have_same_keys`;
    - `placeholders_match_per_key`: the set of `{…}` names is equal in both maps for every key;
    - `tr_falls_back_to_english_then_key`: use a test-only helper that resolves against a given map pair, so global state is not raced;
    - `tr_args_substitutes_once`: value `"{n}"` inserted for `{name}` stays literally `{n}`;
    - `strings_ru_is_complete`.
  - `settings.rs`:
    - old JSON without `language` → `Language::System`;
    - `Language::En` serializes as `"en"`.
  - Run them and capture the RED output.
- [ ] **Step 2: write the locale files and `i18n.rs`.**
  - Move every Russian user-visible string from the Rust files listed above into keys, keeping the Russian wording verbatim in ru.json and writing English in en.json.
  - Replace the literals with `tr`/`tr_args`. `Notice::text()` keeps its signature and uses the current language.
  - Tray: `MenuModel` fields that were `&'static str` become `String`.
  - Comments and doc comments that are in Russian, or that quote Russian UI text, become English.
  - Tests that asserted Russian texts call `set_lang(Lang::Ru)` and keep asserting Russian, or assert via `tr(key)`. Tests that set the global language must not race: put them in one test or guard them with a mutex.
- [ ] **Step 3: language at startup.** At startup the app resolves `settings.language` (System → `sr_win::ui_language_is_russian()`) and calls `set_lang` before building the tray or any window.
- [ ] **Step 4: verify.** Run `cargo test --workspace`, `cargo fmt --all` and `cargo clippy --workspace --all-targets`. Then `grep -rn '[а-яА-ЯёЁ]' crates app/src-tauri/src` must show nothing except test assertions of Russian locale output.
- [ ] **Step 5: commit** `feat: i18n core with English and Russian string maps`.

### Task 2: UI strings, Language setting, live switch

**Files:**
- Modify:
  - `app/ui/index.html`, `region.html`, `indicator.html`;
  - `app/ui/settings/*.js`, `app/ui/region.js`, `app/ui/indicator.js`;
  - `locales/en.json`, `locales/ru.json` (add `ui.*` keys);
  - `app/src-tauri/src/commands.rs` (`get_strings`; `save_ui_settings` gains `language`);
  - `app/src-tauri/src/main.rs` (register the command);
  - `app/src-tauri/src/tray.rs` (rebuild on change);
  - `app/src-tauri/tauri.conf.json`: the main window title is set from Rust at creation and on language change (`settings.window_title` key).

**Interfaces:**
- Consumes everything Task 1 produced.
- Produces:
  - `#[tauri::command] fn get_strings() -> StringsPayload { lang: String, strings: BTreeMap<String,String> }`
  - event `language-changed` (no payload) emitted to all windows;
  - `save_ui_settings(indication, theme, language)`.

- [ ] **Step 1: test first.** A Rust unit test that `StringsPayload` serializes with keys `lang` and `strings`, and that `strings` holds every key of en.json.
- [ ] **Step 2: JS helper.** In `app/ui/settings/core.js`, or a new small `app/ui/i18n.js` shared by all three pages:
  - `await loadStrings()` calls `get_strings`;
  - `t(key, args)` uses the same single-pass `{name}` substitution, falls back to the key, and logs `console.warn` once per missing key;
  - `applyStatic(root)` fills `[data-i18n]` textContent, `[data-i18n-title]`, `[data-i18n-aria]` and `[data-i18n-placeholder]`.
  - Every Russian literal in the HTML and JS moves to `ui.*` keys; the English is new and the Russian is verbatim. `<html lang>` follows the language.
- [ ] **Step 3: Language row.** Settings → General gets a «Language» row (Russian label «Язык») with System / English / Русский. Language names are always shown in their own language. It saves through `save_ui_settings` with the theme and stays available during recording.
- [ ] **Step 4: live switch.**
  - On save, Rust resolves the language, calls `set_lang`, rebuilds the tray menu and tooltip, sets the main window title, and emits `language-changed`.
  - Each page reloads strings and re-renders its texts without losing unsaved field values or the open editor state. Re-rendering from the current state is fine; a full `location.reload()` is not, because it drops held edits.
- [ ] **Step 5: verify.**
  - Run `cargo test --workspace`, fmt and clippy.
  - `grep -rn '[а-яА-ЯёЁ]' app/ui` must show nothing except the literal «Русский» language name, if it is kept in HTML.
  - Real-app check in the isolated debug build, with screenshots of the settings window only:
    1. English by default on a non-Russian Windows; if the machine's Windows is Russian, System shows Russian.
    2. Switch to English, then to Русский: pages, tray menu and window title change live.
    3. An old settings.json without `language` loads.
- [ ] **Step 6: commit** `feat: English UI with a Language setting and live switching`.

### Task 3: README and English documentation

**Files:**
- Create: `README.md`
- Modify (translate to English, in place):
  - `docs/acceptance.md`;
  - `docs/superpowers/specs/2026-12-05-screen-record-design.md`;
  - `docs/superpowers/specs/2026-12-06-indication-and-settings-ui-design.md`;
  - `docs/superpowers/specs/2026-12-06-window-picker-previews-design.md`;
  - the Russian parts of `docs/superpowers/plans/2026-12-06-screen-record.md` and `docs/superpowers/plans/2026-12-06-indication-and-settings-ui.md`.

- [ ] **Step 1: write `README.md`.** Sections:
  - **What Screen Replay is:** a Windows recorder that keeps a rolling pre-roll, so a hotkey saves what already happened, plus a post-roll tail.
  - **Features:** window/region/monitor presets, hotkeys, pre/post-roll, the recording pill excluded from capture, notifications, sounds, tray states, themes, languages, window picker with previews. No audio.
  - **Requirements:** Windows 10 2004+ / 11.
  - **Build and run:** Rust toolchain, `cargo tauri dev`, `cargo tauri build`; the installer path.
  - **Tests:** `cargo test --workspace`.
  - **Project layout:** `crates/core`, `crates/win`, `app/src-tauri`, `app/ui`, `locales`, `docs`.
  - **Adding a language:** add `locales/xx.json`, add it to `Lang`/`Language` and the Language row.
  - **Contributing.**
  - **License:** leave a «License: TBD» line; do not choose one.

  Base every fact on the code and the specs, not on assumptions. Where the language parts of Task 1 and 2 are not merged yet, describe them as in the spec.
- [ ] **Step 2: translate.** Translate the listed docs faithfully. Keep the structure, code blocks, paths and identifiers. Russian UI strings that a doc quotes become the English UI texts where obvious, with the Russian kept in parentheses only when it identifies an exact existing string.
- [ ] **Step 3: verify.** `grep -rln '[а-яА-ЯёЁ]' README.md docs` lists only files where Russian is quoted deliberately; say which in the report.
- [ ] **Step 4: commit** `docs: README and English documentation`.
