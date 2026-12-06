# English-first project and app localization — design

Date: 2026-12-06. Builds on the earlier specs in this folder.

## Why
Screen Replay is going to be open source. The owner wants English as the project language so that others can contribute and maintain it. The app itself should speak English by default and still offer Russian.

## Goals
- The app UI is available in English (default) and Russian. This covers:
  - the settings window, region overlay and pill;
  - the tray menu and tooltip;
  - notifications, validation and error messages;
  - the folder picker title.
- **Language setting.** Settings → General → «Language»: System (default) / English / Русский.
  - System means Russian when the Windows UI language is Russian, English otherwise.
  - A change applies at once, without a restart, like the theme.
- **One source of strings.** `locales/en.json` and `locales/ru.json` at the repo root, a flat `key → text` map with `{name}` placeholders.
  - English is the source of truth.
  - A contributor adds a language by adding a locale file and registering it in the code. (Relaxed from the original "one line in the language list": the real steps touch `Lang`, the `Language` setting, `resolve_lang_with` and the Language radio; the README lists them.)
- **Documentation in English:**
  - a new `README.md` (what the app does, features, build/run/test, project layout, contributing);
  - `docs/acceptance.md`, the specs and the plans translated.
- **Code.** Comments are already English. Russian string literals in Rust and JS are replaced by keys. Tests that assert Russian texts assert keys or English texts instead.

## Non-goals
- More languages.
- Plural rules beyond what the current texts need. Current texts with numbers are phrased to avoid plural forms.
- Translating git history or commit messages.

## Anti-goals
- A missing key shows nothing or crashes. A missing key must fall back to English, then to the key itself.
- The two locale files drift apart. A test fails when their keys or placeholders differ.
- Old settings.json files stop loading. `language` gets a serde default of `"system"`.

## Approach (chosen)
- `sr_core::i18n`:
  - `Lang { En, Ru }`, the current language in a process-wide `RwLock`, `tr(key)` and `tr_args(key, &[(name, value)])`;
  - the JSON files are embedded with `include_str!` and parsed once.
- `Notice::text()` and the app's Rust messages go through it.
- sr-win gets `ui_language_is_russian()` (`GetUserDefaultUILanguage`, primary language 0x19).
- The UI gets the active map through a new command `get_strings() -> {lang, strings}`:
  - JS has `t(key, args)`;
  - static HTML uses `data-i18n` / `data-i18n-title` / `data-i18n-aria` attributes, filled at load.
- **On a language change:**
  - Rust switches the language, rebuilds the tray menu and emits `language-changed`;
  - the open pages re-fetch strings and re-render: settings reloads its texts, the pill and region overlay pick them up the next time they are shown.

### Rejected
- **Separate string files for Rust and JS:** two sources that drift.
- **A JS i18n library:** the project has no bundler and keeps zero external assets.
- **fluent or gettext crates:** heavier than a flat map for about 150 strings.

## Left to the builder
- Key names: dotted by area, e.g. `notice.saved`, `settings.general.theme`.
- The exact English wording: natural, short, Windows-style.
- How each page re-renders after a language change.
