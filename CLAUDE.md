# Screen Replay

Tray screen recorder with a pre-roll buffer. Rust + Tauri 2, Windows and macOS.

## Commands

- Run: `cargo tauri dev`
- Before finishing a change, run what CI runs:
  - `cargo fmt --all --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace`
- Core only (fast): `cargo test -p sr-core`

## Architecture rules

- `crates/core` holds OS-independent logic and is tested on fakes.
  OS calls go in `crates/win` and `crates/mac`.
- The app reaches the OS through `app/src-tauri/src/platform.rs`. Put OS
  `#[cfg]`s there, not in other app modules (`main.rs` has one for macOS
  startup). Keep names the same on both platforms.
- `app/ui` is plain HTML/CSS/JS: no bundler, no external assets.

## Gotchas

- `sr-win` and `sr-mac` compile to nothing on the other OS. Local checks
  prove only the current platform; say so, and rely on CI for the other.
- Some macOS tests are `#[ignore]`d: they need the Screen Recording permission.
- User-visible text goes in `locales/en.json` and `ru.json`, never in string
  literals. Keep keys and placeholders in sync; `<key>@macos` overrides a text
  on macOS.
- Don't change the `com.rkhakov.screen-replay` identifier or the `Screen Replay`
  data folder: installed copies would lose their permission and settings.
  The identifier is in both `tauri.conf.json` and `platform.rs`.

## Conventions

- Commits: `type(scope): summary`, e.g. `fix(mac): …`. Scopes: core, win, mac, app, ui.
  Leave the scope out for repo-wide, docs and CI changes.
- Docs and code comments are in English.
- Don't comment every line or function. Add a comment only for something
  important that the code can't show: a reason, a constraint, an OS quirk.
- `docs/superpowers/` and `docs/acceptance.md` are local notes; don't commit them.

## Read when needed

- Behaviour and file locations: `docs/usage.md`
- Build and macOS signing: `docs/building.md`
- Project layout, adding a language: `docs/development.md`
- Publishing a version: `docs/releasing.md`
