# Screen Record — план реализации

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Windows-приложение в трее, которое непрерывно буферизует выбранное окно/область/монитор и по горячей клавише сохраняет MP4 с запасом N секунд до «старта» и M секунд после «стопа».

**Architecture:** Cargo-workspace из трёх частей. `sr-core` — вся логика без привязки к ОС (настройки, сопоставление окон, кадры, темп кадров, кольцевой буфер, fMP4-писатель, автомат записи, движок) за трейтами `CaptureSource` / `VideoEncoder` / `WindowSystem` / `Notifier`; тестируется на фейках. `sr-win` — реализации трейтов для Windows (WGC, Media Foundation, WinEvent, toast-уведомления). `app` — Tauri 2: трей, хоткеи, окно настроек на простом HTML/JS без сборщика.

**Tech Stack:** Rust stable (MSVC), Tauri 2 (+ плагины `global-shortcut`, `single-instance`, `autostart`, `dialog`), crate `windows` (0.58+), `windows-capture` 1.x, `tauri-winrt-notification`, `serde`/`serde_json`, `uuid`, `chrono`, `dirs`, `crossbeam-channel`, `anyhow`/`thiserror`.

**Spec:** `docs/superpowers/specs/2026-12-05-screen-record-design.md`

## Global Constraints

- Windows 10 1903+ / Windows 11; без жёлтой рамки, где ОС позволяет, иначе с рамкой (не ошибка).
- Выход: MP4 (фрагментированный), H.264, без аудиодорожки; проигрывается «Кино и ТВ»/Media Player и Chrome/Edge.
- Кодирование: аппаратный H.264 MFT, при неудаче — программный MS H.264 Encoder MFT.
- FPS по умолчанию 30, диапазон 1–60. Курсор по умолчанию пишется.
- N (до) и M (после): 0–300 с, по умолчанию 60/60, общие для всех пресетов. N=0 → захват не идёт, пока нет записи.
- Интервал ключевых кадров 1 с. Битрейт по умолчанию `w*h*fps/10` бит/с, ограничен 2–40 Мбит/с.
- Размеры кадра выхода чётные, минимум 64×64.
- Папка по умолчанию `%USERPROFILE%\Videos\ScreenRecord`; имя `<пресет>_ГГГГ-ММ-ДД_ЧЧ-ММ-СС.mp4` (локальное время нажатия «старт»).
- Настройки: `%APPDATA%\ScreenRecord\settings.json`.
- Хоткеи по умолчанию: старт `Ctrl+Shift+F9`, стоп `Ctrl+Shift+F10`, следующий пресет `Ctrl+Shift+F11`; все три должны различаться.
- Активен ровно один пресет; переключение во время записи/хвоста запрещено.
- Никогда не угадывать окно: привязка только при ровно одном совпадении.
- Тексты уведомлений — только из `sr_core::notices` (Task 2).
- Платформенный код (`windows`, WGC, MF) — только в `sr-win`. `sr-core` компилируется без Windows-зависимостей.

## Review Focus

1. **Смена заголовка привязанного окна** (переключение вкладок браузера) не должна отвязывать пресет и не должна вызывать уведомлений. → тест в Task 9.
2. **Нечётные и крошечные размеры окна, DPI-масштабирование** (окно 801×601, 10×10, развёрнутое на 4K при 150%) → выход всегда чётный ≥64, кадр вписан без паники. → тест в Task 4.
3. **Папку нельзя создать / в неё нельзя писать** (путь указывает на файл, диск переполнен) → уведомление «Не удалось сохранить запись…», движок возвращается в буферизацию, а не падает. → тест в Task 9.
4. **Сон/пробуждение, скачок часов** → темп кадров не выдаёт тысячи кадров разом; время в ролике непрерывно. → тест в Task 5.
5. **Имя пресета с недопустимыми символами (`a/b:c?`) и два ролика в одну секунду** → имя очищено, второй файл получает суффикс `_2`. → тест в Task 2.

---

## Структура файлов

```
Cargo.toml                         workspace: crates/core, crates/win, app/src-tauri
crates/core/src/lib.rs             реэкспорт модулей
crates/core/src/settings.rs        Settings, Preset, PresetTarget, валидация, load/save
crates/core/src/naming.rs          имя файла, очистка, суффиксы
crates/core/src/notices.rs         Notice + тексты уведомлений
crates/core/src/matcher.rs         сопоставление окон с пресетом
crates/core/src/frame.rs           BgraFrame, Nv12Frame, crop/letterbox/конвертация, output_size
crates/core/src/pacer.rs           постоянный FPS
crates/core/src/h264.rs            Annex B → AVCC, извлечение SPS/PPS
crates/core/src/ringbuffer.rs      кольцевой буфер GOP
crates/core/src/fmp4.rs            fMP4-писатель
crates/core/src/recorder.rs        автомат состояний записи
crates/core/src/platform.rs        трейты ОС + общие типы
crates/core/src/engine.rs          движок: связывает всё, Engine::handle/tick + spawn_engine
crates/core/src/fakes.rs           фейки трейтов (feature "fakes")
crates/core/tests/engine.rs        сценарные тесты движка
crates/win/src/{lib,windows_list,monitors,win_events,capture,encoder,notify}.rs
crates/win/tests/{windows_list,capture,encoder}.rs
crates/win/examples/smoke.rs       ручная проверка конвейера
app/src-tauri/src/{main,state,tray,hotkeys,commands}.rs
app/src-tauri/tauri.conf.json
app/ui/{index.html,settings.js,styles.css,region.html,region.js}
```

---

### Task 1: Инструменты и каркас workspace

**Files:**
- Create: `Cargo.toml`, `.gitignore`, `crates/core/Cargo.toml`, `crates/core/src/lib.rs`, `crates/win/Cargo.toml`, `crates/win/src/lib.rs`

**Interfaces:**
- Produces: crates `sr-core` (feature `fakes`), `sr-win` (зависит от `sr-core`).

- [ ] **Step 1: Установить Rust (MSVC) и проверить C++ build tools**

Run: `winget install --id Rustlang.Rustup -e` затем `rustup default stable-x86_64-pc-windows-msvc`
Run: `"C:/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe" -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property displayName`
Expected: `rustc --version` печатает версию; vswhere печатает «Visual Studio Community 2022». Если vswhere пуст — остановиться и попросить пользователя доустановить компонент «Desktop development with C++» (это его действие в установщике VS).

- [ ] **Step 2: `git init`, workspace с двумя пустыми crate, `.gitignore` (`target/`, `app/src-tauri/gen/`)**

- [ ] **Step 3: Проверка**

Run: `cargo test --workspace`
Expected: сборка успешна, 0 тестов, 0 ошибок.

- [ ] **Step 4: Commit** — `chore: workspace scaffold`

---

### Task 2: Настройки, имена файлов, тексты уведомлений

**Files:**
- Create: `crates/core/src/settings.rs`, `crates/core/src/naming.rs`, `crates/core/src/notices.rs`
- Test: в тех же файлах (`#[cfg(test)]`)

**Interfaces:**
- Produces:
  - `pub type PresetId = uuid::Uuid;`
  - `pub struct Preset { pub id: PresetId, pub name: String, pub target: PresetTarget }`
  - `pub enum PresetTarget { Window { exe_name: String, title_contains: String }, Monitor { device_name: String, width: u32, height: u32 }, Region { device_name: String, monitor_width: u32, monitor_height: u32, rect: Rect } }`
  - `pub struct Rect { pub x: i32, pub y: i32, pub w: u32, pub h: u32 }`
  - `pub struct Hotkeys { pub start: String, pub stop: String, pub next_preset: String }` (формат строк плагина global-shortcut, напр. `"Ctrl+Shift+F9"`)
  - `pub struct Settings { pub pre_roll_secs: u32, pub post_roll_secs: u32, pub fps: u32, pub capture_cursor: bool, pub output_dir: PathBuf, pub hotkeys: Hotkeys, pub autostart: bool, pub presets: Vec<Preset>, pub active_preset: Option<PresetId> }` — `Default` по Global Constraints; serde с `#[serde(default)]` на уровне struct.
  - `Settings::validate(&self) -> Result<(), SettingsError>`; `Settings::load(path: &Path) -> Settings` (нет/битый файл → `Default`, битый файл переименовать в `settings.json.bak`); `Settings::save(&self, path: &Path) -> io::Result<()>` (через временный файл + rename); `Settings::active(&self) -> Option<&Preset>`; `Settings::next_preset_id(&self) -> Option<PresetId>` (по кругу).
  - `pub fn buffer_memory_estimate_bytes(w: u32, h: u32, fps: u32, secs: u32) -> u64` = `default_bitrate(w,h,fps)/8*secs`; `pub fn default_bitrate(w: u32, h: u32, fps: u32) -> u32`.
  - `naming::file_name(preset_name: &str, started: chrono::NaiveDateTime) -> String`; `naming::unique_path(dir: &Path, file_name: &str) -> PathBuf`.
  - `pub enum Notice { PresetNotFound(String), PresetFound(String), PresetSwitched(String), SwitchBlocked, Minimized, WindowClosed(String), ResizeRestart, Saved(PathBuf), SaveFailed(String), MonitorChanged(String), NoPresets }` + `impl Notice { pub fn text(&self) -> String; pub fn opens_file(&self) -> Option<&Path> }`.

Тексты (точные):
| Notice | text() |
|---|---|
| PresetNotFound(n) | `Пресет «{n}» не нашёл окно — настройте заново` |
| PresetFound(n) | `Пресет «{n}» нашёл окно` |
| PresetSwitched(n) | `Активный пресет: {n}` |
| SwitchBlocked | `Идёт запись — пресет можно сменить после сохранения` |
| Minimized | `Окно свёрнуто — на записи его не видно` |
| WindowClosed(n) | `Окно пресета «{n}» закрыто` |
| ResizeRestart | `Размер окна изменился — запас «до» набирается заново` |
| Saved(p) | `Запись сохранена: {имя файла}` |
| SaveFailed(e) | `Не удалось сохранить запись: {e}` |
| MonitorChanged(n) | `Монитор пресета «{n}» изменился — настройте заново` |
| NoPresets | `Нет активного пресета — создайте его в настройках` |

- [ ] **Step 1: Тесты**

```rust
#[test] fn defaults_match_spec() { let s = Settings::default();
  assert_eq!((s.pre_roll_secs, s.post_roll_secs, s.fps, s.capture_cursor, s.autostart), (60, 60, 30, true, false));
  assert_eq!(s.hotkeys.start, "Ctrl+Shift+F9"); assert!(s.output_dir.ends_with("Videos\\ScreenRecord") || s.output_dir.ends_with("Videos/ScreenRecord")); }
#[test] fn validate_rejects_out_of_range() { /* pre 301, post 301, fps 0, fps 61, одинаковые хоткеи start==stop → Err; 300/300/60 → Ok */ }
#[test] fn load_missing_or_corrupt_gives_default() { /* tempdir; мусор в файле → Default и появился settings.json.bak */ }
#[test] fn save_load_roundtrip_all_target_kinds() { /* по одному пресету каждого типа */ }
#[test] fn next_preset_cycles() { /* 3 пресета: a→b→c→a; без пресетов → None */ }
#[test] fn file_name_format() { assert_eq!(file_name("Браузер", dt(2026,12,5,14,30,12)), "Браузер_2026-12-05_14-30-12.mp4"); }
#[test] fn file_name_sanitizes() { assert_eq!(file_name("a/b:c?*", dt(..)), "a_b_c__2026-..."); assert!(file_name("  ", dt(..)).starts_with("record_")); }
#[test] fn unique_path_adds_suffix() { /* файл X.mp4 существует → X_2.mp4; X_2 тоже → X_3.mp4 */ }
#[test] fn bitrate_clamped() { assert_eq!(default_bitrate(1920,1080,30), 6_220_800); assert_eq!(default_bitrate(64,64,1), 2_000_000); assert_eq!(default_bitrate(7680,4320,60), 40_000_000); }
#[test] fn notice_texts() { assert_eq!(Notice::Minimized.text(), "Окно свёрнуто — на записи его не видно"); assert_eq!(Notice::Saved("C:/v/a.mp4".into()).text(), "Запись сохранена: a.mp4"); }
```
Недопустимые символы в имени: `<>:"/\|?*` и управляющие → `_`; пустое после trim → `record`.

- [ ] **Step 2: `cargo test -p sr-core` → FAIL (нет модулей)**
- [ ] **Step 3: Реализовать**
- [ ] **Step 4: `cargo test -p sr-core` → PASS**
- [ ] **Step 5: Commit** — `feat(core): settings, naming, notices`

---

### Task 3: Сопоставление окон

**Files:**
- Create: `crates/core/src/platform.rs` (только типы ниже; трейты — в Task 9), `crates/core/src/matcher.rs`

**Interfaces:**
- Produces:
  - `pub struct WindowId(pub isize);` (Copy, Eq, Hash) — HWND.
  - `pub struct WindowInfo { pub id: WindowId, pub exe_name: String, pub title: String }`
  - `pub enum MatchResult { Unique(WindowId), NotFound, Ambiguous(usize) }`
  - `pub fn match_window(exe_name: &str, title_contains: &str, windows: &[WindowInfo]) -> MatchResult` — exe сравнивается без учёта регистра по имени файла; заголовок — подстрока без учёта регистра (Unicode `to_lowercase`); пустая подстрока совпадает с любым заголовком.
  - `pub fn suggest_title_part(title: &str) -> String` — для автоподстановки: заголовок целиком, без хвоста ` - <имя приложения>` если он есть (последний ` - ` / ` — `); trim.

- [ ] **Step 1: Тесты** — `unique_match`, `exe_case_insensitive` (`Chrome.EXE` ≈ `chrome.exe`), `title_substring_case_insensitive_cyrillic` («ПРОЕКТ» в «Мой проект - Chrome»), `two_matches_is_ambiguous` (→ `Ambiguous(2)`), `no_match` (→ `NotFound`), `empty_title_part_matches_exe_only`, `suggest_strips_app_suffix` (`"Docs — Мой проект - Google Chrome"` → `"Docs — Мой проект"`).
- [ ] **Step 2: FAIL → Step 3: реализовать → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): window matcher`

---

### Task 4: Кадры — обрезка, вписывание, NV12

**Files:**
- Create: `crates/core/src/frame.rs`

**Interfaces:**
- Produces:
  - `pub struct BgraFrame { pub width: u32, pub height: u32, pub data: Vec<u8> }` (stride = width*4)
  - `pub struct Nv12Frame { pub width: u32, pub height: u32, pub data: Vec<u8> }` (Y-плоскость, затем UV, размер `w*h*3/2`)
  - `pub fn output_size(src_w: u32, src_h: u32) -> (u32, u32)` — округление вниз до чётного, минимум 64.
  - `pub fn crop(src: &BgraFrame, rect: Rect) -> BgraFrame` — rect обрезается по границам кадра.
  - `pub fn letterbox_to_nv12(src: &BgraFrame, out_w: u32, out_h: u32) -> Nv12Frame` — масштаб с сохранением пропорций (билинейный или ближайший сосед — на выбор; точность цвета BT.709 limited range), центрирование, поля чёрные (Y=16, UV=128). Если `src` совпадает по размеру — без масштабирования.

- [ ] **Step 1: Тесты** — `output_size_even_and_min` (801×601→800×600, 10×10→64×64, 3840×2160→3840×2160), `crop_clamps_to_frame`, `same_size_white_is_white` (белый BGRA → все Y≈235, UV≈128), `letterbox_wide_source_has_black_bars_top_bottom` (источник 200×50 красный → выход 100×100: строки 0..24 Y=16, центр не 16), `tiny_source_does_not_panic` (1×1 → 64×64), `nv12_len` (`w*h*3/2`).
- [ ] **Step 2: FAIL → Step 3: реализовать → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): frame crop/letterbox/nv12`

---

### Task 5: Постоянный FPS

**Files:**
- Create: `crates/core/src/pacer.rs`

**Interfaces:**
- Produces:
  - `pub struct FramePacer` — `new(fps: u32, out_w: u32, out_h: u32)`; `fn push(&mut self, frame: Nv12Frame)` (запомнить последний кадр); `fn tick(&mut self, now: Duration) -> Option<(Nv12Frame, Duration)>` — возвращает кадр и его pts, когда `now >= next_due`; `fn pts_now(&self) -> Duration` (pts следующего кадра).
  - pts = `index * 1/fps` (не от часов), поэтому пауза часов не создаёт дыр в ролике.
  - Не более одного кадра за вызов `tick`; если `now - next_due > 1 с` — `next_due = now` (пропуск, без догоняющей очереди).
  - Пока не было ни одного `push` — `tick` возвращает `None`.

- [ ] **Step 1: Тесты** — `no_frame_before_first_push`, `emits_at_fps` (fps 30: tick каждые 1/30 с на протяжении 1 с → 30 кадров, pts 0, 33.33мс, …), `repeats_last_frame_when_no_new` (push один раз → 30 кадров за секунду, все одинаковые), `clock_jump_does_not_burst` (после 3600 с паузы 10 вызовов tick подряд с тем же now → ровно 1 кадр; pts следующего = pts прошлого + 1/fps).
- [ ] **Step 2: FAIL → Step 3: реализовать → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): frame pacer`

---

### Task 6: H.264-утилиты и кольцевой буфер

**Files:**
- Create: `crates/core/src/h264.rs`, `crates/core/src/ringbuffer.rs`

**Interfaces:**
- Produces:
  - `pub struct EncodedSample { pub pts: Duration, pub duration: Duration, pub keyframe: bool, pub data: Vec<u8> }` — data в формате AVCC (4-байтные длины NAL), без SPS/PPS.
  - `pub struct AvcConfig { pub sps: Vec<u8>, pub pps: Vec<u8>, pub width: u32, pub height: u32 }`
  - `h264::annexb_to_avcc(annexb: &[u8]) -> (Vec<u8>, Option<Vec<u8>>, Option<Vec<u8>>)` — (данные без SPS/PPS/AUD, sps, pps). Стартовые коды 3 и 4 байта.
  - `pub struct RingBuffer` — `new(window: Duration)`; `push(&mut self, s: EncodedSample)` — сэмплы группируются в GOP по ключевым кадрам; сэмплы до первого ключевого кадра отбрасываются; удаляется самый старый GOP, пока оставшиеся покрывают ≥ `window`; `snapshot(&self) -> Vec<EncodedSample>` (копия, начинается с ключевого кадра); `clear()`; `len_bytes() -> usize`. `window == 0` → `push` ничего не хранит.

- [ ] **Step 1: Тесты** — `annexb_splits_sps_pps` (синтетический поток `00 00 00 01 67 .. 00 00 01 68 .. 00 00 00 01 65 ..` → sps начинается с 0x67, pps с 0x68, data = `[len32][65 ..]`), `annexb_drops_aud` (NAL type 9), `ring_starts_with_keyframe`, `ring_keeps_at_least_window` (fps 30, GOP 1 с, window 5 с, 20 с сэмплов → snapshot 5–6 с, первый keyframe), `ring_zero_window_stores_nothing`, `ring_drops_leading_non_key`.
- [ ] **Step 2: FAIL → Step 3: реализовать → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): h264 utils and ring buffer`

---

### Task 7: Писатель фрагментированного MP4

**Files:**
- Create: `crates/core/src/fmp4.rs`

**Interfaces:**
- Consumes: `EncodedSample`, `AvcConfig` (Task 6).
- Produces: `pub struct Fmp4Writer<W: Write>` — `new(out: W, cfg: &AvcConfig, timescale: u32) -> io::Result<Self>` пишет `ftyp` (major `isom`, brands `isom iso6 avc1 mp41`) + `moov` (mvhd, trak/tkhd/mdia/mdhd/hdlr `vide`/minf/vmhd/dinf/stbl с `avc1`+`avcC` и пустыми таблицами, `mvex/trex`); `write_sample(&mut self, s: &EncodedSample) -> io::Result<()>` — копит сэмплы, на каждом ключевом кадре (кроме первого) сбрасывает фрагмент `moof`(mfhd, traf: tfhd с default-base-is-moof, tfdt, trun с длительностями/размерами/флагами sync) + `mdat` и делает `flush`; `finish(self) -> io::Result<W>` — сбрасывает остаток. pts сэмплов перебазируются так, что первый сэмпл = 0. timescale = 90000.

Свой минимальный разборщик боксов для тестов — в `#[cfg(test)]` модуле (обход `size/type`).

- [ ] **Step 1: Тесты** — `init_segment_structure` (боксы верхнего уровня начинаются `ftyp, moov`; в moov есть `mvex`, `avc1`, `avcC` с нашими sps/pps), `fragments_per_gop` (3 GOP по 30 сэмплов → 3 пары `moof/mdat`), `trun_totals` (сумма размеров в trun = размер payload mdat; сумма длительностей = 3 с в timescale 90000), `rebases_pts` (первый tfdt = 0, если первый сэмпл pts=17 с), `truncated_file_keeps_complete_fragments` (обрезать байты после 2-го фрагмента → разборщик видит 2 целых фрагмента; документирует устойчивость к сбоям).
- [ ] **Step 2: FAIL → Step 3: реализовать → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): fragmented mp4 writer`

---

### Task 8: Автомат записи

**Files:**
- Create: `crates/core/src/recorder.rs`

**Interfaces:**
- Consumes: `Notice` (Task 2).
- Produces:
  - `pub enum RecState { NoTarget, Ready, Recording, Tail { until: Duration } }` — `Ready` = цель привязана (буферизация идёт, если N>0).
  - `pub enum Input { TargetFound, TargetLost, StartPressed { now: Duration }, StopPressed { now: Duration }, SampleWritten { pts: Duration }, NextPresetPressed, ResizeSettled, Minimized(bool) }`
  - `pub enum NoticeKind { PresetFound, SwitchBlocked, Minimized, WindowClosed, ResizeRestart }` — автомат не знает имён; движок превращает `NoticeKind` в `Notice`, подставляя имя активного пресета.
  - `pub enum Output { StartPipeline, StopPipeline, RestartPipeline, BeginFile, EndFile, RetrySearch, SwitchToNextPreset, Notify(NoticeKind) }`
  - `pub struct Recorder` — `new(pre_roll: Duration, post_roll: Duration)`; `state(&self) -> RecState`; `handle(&mut self, i: Input) -> Vec<Output>`.

Таблица переходов (всё, чего нет в таблице, — игнорируется без вывода):
| Состояние | Вход | Выход | Новое состояние |
|---|---|---|---|
| NoTarget | TargetFound | `StartPipeline` если N>0, `Notify(PresetFound)` | Ready |
| NoTarget | StartPressed | `RetrySearch` | NoTarget (движок при успехе шлёт TargetFound, затем повторяет StartPressed) |
| Ready | StartPressed | `StartPipeline` если N=0, `BeginFile` | Recording |
| Ready | ResizeSettled | `RestartPipeline` если N>0, `Notify(ResizeRestart)` | Ready |
| Recording | StopPressed{now} | — если M=0 то `EndFile` (+`StopPipeline` если N=0) | Tail{now+M} или Ready |
| Tail{until} | SampleWritten{pts≥until} | `EndFile` (+`StopPipeline` если N=0); если был отложенный ResizeSettled — `RestartPipeline`+`Notify(ResizeRestart)` | Ready |
| Recording/Tail | ResizeSettled | запомнить «отложено» | без изменений |
| Recording/Tail | NextPresetPressed | `Notify(SwitchBlocked)` | без изменений |
| Ready/NoTarget | NextPresetPressed | `StopPipeline` (если запущен), `SwitchToNextPreset` | NoTarget |
| любое | TargetLost | `EndFile` если Recording/Tail; `StopPipeline` если запущен; `Notify(WindowClosed)` | NoTarget |
| Ready/Recording/Tail | Minimized(true) | `Notify(Minimized)` | без изменений |

- [ ] **Step 1: Тесты** — по строке таблицы на тест, плюс: `double_start_ignored`, `stop_when_ready_ignored`, `start_during_tail_ignored`, `zero_pre_roll_no_pipeline_until_start`, `zero_post_roll_ends_immediately`, `resize_during_recording_deferred_until_end`.
- [ ] **Step 2: FAIL → Step 3: реализовать → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(core): recorder state machine`

---

### Task 9: Трейты ОС, фейки и движок

**Files:**
- Modify: `crates/core/src/platform.rs`
- Create: `crates/core/src/engine.rs`, `crates/core/src/fakes.rs`, `crates/core/tests/engine.rs`

**Interfaces:**
- Consumes: всё из Tasks 2–8.
- Produces (в `platform.rs`):
  - `pub enum CaptureTarget { Window(WindowId), Monitor { device_name: String }, Region { device_name: String, rect: Rect } }`
  - `pub enum CaptureEvent { Frame(BgraFrame), Closed }`
  - `pub trait CaptureSource: Send { fn start(&mut self, target: &CaptureTarget, cursor: bool, sink: Box<dyn FnMut(CaptureEvent) + Send>) -> anyhow::Result<()>; fn stop(&mut self); }`
  - `pub struct EncoderParams { pub width: u32, pub height: u32, pub fps: u32, pub bitrate: u32, pub keyframe_interval: Duration }`
  - `pub trait VideoEncoder: Send { fn encode(&mut self, f: &Nv12Frame, pts: Duration) -> anyhow::Result<Vec<EncodedSample>>; fn config(&self) -> Option<AvcConfig>; }` — `config()` доступен не позже первого возвращённого сэмпла.
  - `pub struct MonitorInfo { pub device_name: String, pub width: u32, pub height: u32, pub x: i32, pub y: i32 }`
  - `pub trait WindowSystem: Send + Sync { fn list_windows(&self) -> Vec<WindowInfo>; fn is_alive(&self, id: WindowId) -> bool; fn is_minimized(&self, id: WindowId) -> bool; fn monitors(&self) -> Vec<MonitorInfo>; }`
  - `pub trait Notifier: Send + Sync { fn notify(&self, n: &Notice); }`
  - `pub trait FileSink { fn create(&self, path: &Path) -> io::Result<Box<dyn Write + Send>>; }` (реальная — `std::fs`, создаёт папку).
- Produces (в `engine.rs`):
  - `pub enum Command { Start, Stop, NextPreset, SettingsChanged(Settings), WindowsChanged, Capture(CaptureEvent), Shutdown }`
  - `pub struct EngineDeps { pub capture: Box<dyn Fn() -> Box<dyn CaptureSource> + Send>, pub encoder: Box<dyn Fn(&EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>> + Send>, pub windows: Arc<dyn WindowSystem>, pub notifier: Arc<dyn Notifier>, pub files: Box<dyn FileSink + Send>, pub now_local: Box<dyn Fn() -> chrono::NaiveDateTime + Send>, pub on_state: Box<dyn Fn(RecState) + Send>, pub on_settings: Box<dyn Fn(&Settings) + Send> }` — `on_state` вызывается при каждой смене состояния (трей), `on_settings` — когда движок сам меняет настройки (смена активного пресета), чтобы приложение их сохранило.
  - `pub struct Engine` — `new(deps, settings, tx: Sender<Command>) -> Self` (tx нужен, чтобы колбэк захвата слал `Command::Capture`); `handle(&mut self, c: Command, now: Duration)`; `tick(&mut self, now: Duration)`; `state(&self) -> RecState`.
  - `pub fn spawn_engine(deps, settings) -> (Sender<Command>, JoinHandle<()>)` — поток: `recv_timeout(1/fps)` → `handle`, затем `tick(Instant-based now)`.

Поведение движка, которое не следует из автомата:
- Активация пресета: Window → `match_window` по `list_windows()`; Monitor/Region → найти монитор с тем же `device_name` и размером, иначе `Notice::MonitorChanged`. Нет активного пресета → `Notice::NoPresets` на Start.
- Пайплайн: захват → `Command::Capture(Frame)` → (Region: `crop`) → при первом кадре фиксируется `output_size` и создаётся кодировщик → `letterbox_to_nv12` → `pacer.push`; в `tick` кадр из пейсера → `encode` → каждый сэмпл в `RingBuffer` и, если файл открыт, в `Fmp4Writer` → `Input::SampleWritten`.
- `BeginFile`: путь = `unique_path(output_dir, file_name(preset, now_local()))`; писатель получает `snapshot()` буфера, затем живые сэмплы. Ошибка создания/записи → `Notice::SaveFailed(e)`, файл закрыть, автомат → Ready (через `EndFile`-эквивалент), буфер продолжает работать.
- `EndFile` → `finish()`, `Notice::Saved(path)`.
- Смена размера: если размер источника отличается от зафиксированного и держится 2 с → `Input::ResizeSettled`.
- Свёрнутость: в `tick` раз в ~250 мс `is_minimized` для Window; переход false→true → `Input::Minimized(true)`.
- Закрытие: `CaptureEvent::Closed` или `!is_alive` → `Input::TargetLost`.
- `WindowsChanged` (от WinEvent): если `NoTarget` и пресет — Window → повторить поиск; `Unique` → `TargetFound`. В других состояниях игнорировать (смена заголовка привязанного окна ничего не делает).
- `NextPreset` → `settings.next_preset_id()`, `Notice::PresetSwitched`, сохранить настройки, активировать новый.
- `SettingsChanged`: разрешено только вне записи (UI блокирует); пересоздаёт пайплайн и активирует пресет заново.

- [ ] **Step 1: Фейки в `fakes.rs`** — `FakeWindows` (изменяемый список окон, флаги minimized/alive), `FakeCapture` (сохраняет sink, тест сам шлёт кадры через `Engine::handle(Command::Capture(..))`), `FakeEncoder` (каждый кадр → сэмпл, keyframe каждые fps кадров, фиксированный AvcConfig), `RecordingNotifier` (Vec<Notice>), `MemFiles` (HashMap<PathBuf, Arc<Mutex<Vec<u8>>>>, режим «ошибка»).

- [ ] **Step 2: Сценарные тесты в `tests/engine.rs`** (fps 10, время двигается вызовами `tick`)
  - `preroll_included`: N=5, M=2; 20 с кадров, Start, 3 с, Stop, 3 с → один файл; суммарная длительность по разбору ≈ 5..6 + 3 + 2 с; Notice::Saved.
  - `tail_continues_after_stop`: до истечения M файл не закрыт.
  - `zero_preroll_no_capture_until_start`: N=0 → `FakeCapture` не запущен до Start; после сохранения снова остановлен.
  - `ambiguous_window_not_bound`: два подходящих окна → Notice::PresetNotFound; Start → снова PresetNotFound, файла нет.
  - `late_window_binds_via_windows_changed`: окна нет → потом появляется одно, `WindowsChanged` → Notice::PresetFound, буфер идёт.
  - `title_change_after_bind_ignored` (Review Focus 1): после привязки поменять заголовок в FakeWindows + `WindowsChanged` → нет уведомлений, состояние Ready, запись работает.
  - `window_closed_during_recording_saves`: Closed посреди записи → файл сохранён, Notice::WindowClosed и Saved, состояние NoTarget.
  - `next_preset_blocked_while_recording`.
  - `resize_restarts_buffer_when_ready`: кадры другого размера 2 с → Notice::ResizeRestart, следующий файл в новом размере.
  - `save_failure_reported` (Review Focus 3): MemFiles в режиме ошибки → Notice::SaveFailed, состояние Ready, следующий Start при исправленных файлах работает.
  - `region_crops`: Region-пресет → кадры, переданные в кодировщик, имеют размер rect.
- [ ] **Step 3: FAIL → Step 4: реализовать `engine.rs` → Step 5: `cargo test -p sr-core --features fakes` PASS**
- [ ] **Step 6: Commit** — `feat(core): engine with fakes and scenario tests`

---

### Task 10: Windows — окна, мониторы, события окон

**Files:**
- Create: `crates/win/src/windows_list.rs`, `crates/win/src/monitors.rs`, `crates/win/src/win_events.rs`, `crates/win/examples/test_window.rs` (хелпер: создаёт окно с заголовком из аргумента, живёт до закрытия/kill)
- Test: `crates/win/tests/windows_list.rs`

**Interfaces:**
- Produces:
  - `pub struct WinWindowSystem;` реализует `WindowSystem`. `list_windows`: `EnumWindows`; видимые, не cloaked (`DwmGetWindowAttribute(DWMWA_CLOAKED)`), без `WS_EX_TOOLWINDOW`, с непустым заголовком, без владельца; exe — `QueryFullProcessImageNameW` → имя файла; окна своего процесса исключить. `is_minimized` = `IsIconic`; `is_alive` = `IsWindow`. `monitors`: `EnumDisplayMonitors` + `GetMonitorInfoW` (`szDevice`, физические пиксели; процесс Per-Monitor-V2 DPI aware).
  - `pub fn watch_windows(on_change: impl Fn() + Send + 'static) -> WatchHandle` — отдельный поток с message loop, `SetWinEventHook(EVENT_OBJECT_SHOW..EVENT_OBJECT_NAMECHANGE, WINEVENT_OUTOFCONTEXT)` только для `OBJID_WINDOW`/`CHILDID_SELF`; вызовы `on_change` прорежены до одного на 300 мс. `Drop` у `WatchHandle` снимает хук и завершает поток.

- [ ] **Step 1: Тест** — `finds_own_test_window`: тест создаёт в отдельном процессе-хелпере (`examples/test_window.rs`, запускается через `cargo run --example`) окно с заголовком `sr-test-<uuid>`; `list_windows()` содержит его с exe `test_window.exe`; `match_window("test_window.exe", "<uuid>")` → Unique. `watch_fires_on_new_window`: запуск хелпера после `watch_windows` → колбэк вызван в течение 2 с. `monitors_nonempty`: хотя бы один монитор с ненулевым размером.
- [ ] **Step 2: FAIL → Step 3: реализовать → Step 4: `cargo test -p sr-win --test windows_list` PASS**
- [ ] **Step 5: Commit** — `feat(win): window list, monitors, window events`

---

### Task 11: Windows — захват (WGC)

**Files:**
- Create: `crates/win/src/capture.rs`
- Test: `crates/win/tests/capture.rs`

**Interfaces:**
- Consumes: `CaptureSource`, `CaptureTarget`, `CaptureEvent`, `BgraFrame`.
- Produces: `pub struct WgcCapture` реализует `CaptureSource` на crate `windows-capture` (зафиксировать последнюю 1.x в Cargo.toml и адаптироваться к её `Settings::new`). Цвет BGRA8; курсор по флагу; рамка — `WithoutBorder`, при ошибке старта повтор с `Default`; кадры без padding копируются в `BgraFrame`; `on_closed` → `CaptureEvent::Closed`. Monitor/Region — захват монитора по `device_name` (обрезку делает движок). `stop()` останавливает захват и дожидается потока.

- [ ] **Step 1: Тесты** — `captures_test_window_frame` (хелпер из Task 10, Window-захват: первый кадр за ≤2 с, размер ≈ клиентской области окна ±рамка), `captures_primary_monitor` (размер = размер монитора), `closed_event_on_window_close` (убить хелпер → `Closed` за ≤2 с), `stop_is_clean` (start/stop 5 раз подряд без зависаний).
- [ ] **Step 2: FAIL → Step 3: реализовать → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(win): WGC capture`

---

### Task 12: Windows — кодировщик Media Foundation

**Files:**
- Create: `crates/win/src/encoder.rs`
- Test: `crates/win/tests/encoder.rs`

**Interfaces:**
- Consumes: `VideoEncoder`, `EncoderParams`, `Nv12Frame`, `EncodedSample`, `AvcConfig`, `h264::annexb_to_avcc`.
- Produces: `pub fn create_encoder(p: &EncoderParams) -> anyhow::Result<Box<dyn VideoEncoder>>` — сначала `MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, NV12 → H264)`; аппаратный MFT асинхронный — разблокировать `MF_TRANSFORM_ASYNC_UNLOCK`, обслуживать `METransformNeedInput`/`METransformHaveOutput` синхронно внутри `encode` (через `IMFMediaEventGenerator::GetEvent`). Если создание/настройка не удалась — программный `CLSID_MSH264EncoderMFT` (синхронный). Настройки через `ICodecAPI`: CBR/`eAVEncCommonRateControlMode_CBR`, `CODECAPI_AVEncMPVGOPSize = fps*keyframe_interval`, low latency, B-кадры 0, профиль High (fallback Main). Выход Annex B → `annexb_to_avcc`; SPS/PPS — из первого ключевого кадра или `MF_MT_MPEG_SEQUENCE_HEADER`. `pub fn encoder_kind(&self) -> &'static str` («hardware»/«software») — для лога. `MFStartup` один раз на процесс.

- [ ] **Step 1: Тесты** — `encodes_synthetic_frames` (1280×720, 30 fps, 90 кадров градиента → ≥85 сэмплов, первый keyframe, keyframe примерно каждые 30, `config()` Some, sps[0]&0x1f==7), `pts_monotonic`, `software_fallback_works` (принудительно через `create_software_encoder` — тот же набор проверок), `odd_free_sizes` (64×64 и 3840×2160 создаются).
- [ ] **Step 2: FAIL → Step 3: реализовать → Step 4: PASS**
- [ ] **Step 5: Commit** — `feat(win): media foundation h264 encoder`

---

### Task 13: Windows — уведомления и сквозная ручная проверка

**Files:**
- Create: `crates/win/src/notify.rs`, `crates/win/examples/smoke.rs`

**Interfaces:**
- Produces: `pub struct ToastNotifier { app_id: String }` реализует `Notifier` через `tauri-winrt-notification`; для `Notice::Saved(path)` — обработчик активации запускает `explorer.exe /select,"<path>"`. До установки (нет AppUserModelID) использовать `POWERSHELL_APP_ID` из crate.
- `examples/smoke.rs`: аргументы `--exe <name> --title <part> --pre 5 --post 3 --record 4 --out <dir>`; собирает реальный `Engine` с `WgcCapture`/`create_encoder`/`WinWindowSystem`/`ToastNotifier`, ждёт `pre` с, шлёт Start, через `record` с Stop, ждёт сохранения, печатает путь.

- [ ] **Step 1: Запустить смоук** на окне Блокнота: `cargo run -p sr-win --example smoke -- --exe notepad.exe --title "" --pre 5 --post 3 --record 4 --out %TEMP%\sr`
Expected: тост «Запись сохранена: …», файл ~12 с, открывается в «Кино и ТВ» и в Edge; клик по тосту открывает Проводник с выделенным файлом.
- [ ] **Step 2: Повторить, свернув Блокнот во время записи** → тост «Окно свёрнуто…», в ролике последний кадр.
- [ ] **Step 3: Commit** — `feat(win): toast notifier and smoke example`

---

### Task 14: Приложение Tauri — трей, хоткеи, запуск

**Files:**
- Create: `app/src-tauri/Cargo.toml`, `app/src-tauri/tauri.conf.json`, `app/src-tauri/build.rs`, `app/src-tauri/src/{main,state,tray,hotkeys}.rs`, `app/ui/index.html` (заглушка)
- Install: `cargo install tauri-cli --version "^2" --locked`

**Interfaces:**
- Consumes: `spawn_engine`, `Command`, `Settings`, `sr-win` реализации, `watch_windows`.
- Produces:
  - `state::AppState { tx: Sender<Command>, settings: Mutex<Settings>, settings_path: PathBuf, recording: Arc<AtomicBool> }` (Tauri managed state).
  - `hotkeys::apply(app: &AppHandle, h: &Hotkeys) -> Result<(), Vec<String>>` — снимает старые, регистрирует новые; возвращает строки хоткеев, которые не удалось зарегистрировать.
  - `tray::rebuild(app: &AppHandle, s: &Settings, recording: bool)` — меню: заголовок состояния («Буфер идёт» / «Идёт запись» / «Окно не найдено»), радио-пункты пресетов (активный отмечен; во время записи неактивны), «Начать запись», «Остановить запись», «Настройки…», «Открыть папку записей», «Выход».

Поведение:
- Окно главное скрыто, `skipTaskbar`; приложение живёт в трее; закрытие окна настроек прячет его.
- `single-instance`: второй запуск открывает окно настроек первого.
- `autostart` плагин включается/выключается по `settings.autostart`.
- Движок сообщает о смене состояния через колбэк → `tray::rebuild`.
- Хоткей занят → уведомление при старте и сообщение в окне настроек (Task 15).
- Процесс Per-Monitor-V2 DPI aware (манифест Tauri по умолчанию — проверить).

- [ ] **Step 1: `cargo tauri dev` из `app/`** → иконка в трее, меню открывается; с пресетом, вручную добавленным в settings.json (Блокнот), хоткеи `Ctrl+Shift+F9/F10` пишут файл с тостом; `Ctrl+Shift+F11` переключает пресет с тостом; второй запуск exe не создаёт второй иконки.
- [ ] **Step 2: Commit** — `feat(app): tray app with hotkeys`

---

### Task 15: Окно настроек и выбор области

**Files:**
- Create: `app/src-tauri/src/commands.rs`, `app/ui/{index.html,settings.js,styles.css,region.html,region.js}`

**Interfaces:**
- Produces (Tauri commands):
  - `get_settings() -> Settings`; `save_settings(s: Settings) -> Result<Vec<String>, String>` (валидация → сохранение → `SettingsChanged` → `hotkeys::apply`; возвращает занятые хоткеи; отказ, если идёт запись: `"Нельзя менять настройки во время записи"`).
  - `list_windows() -> Vec<WindowInfo>` (+ `suggest_title_part` для каждого); `list_monitors() -> Vec<MonitorInfo>`.
  - `pick_region(device_name: String) -> Option<Rect>` — открывает прозрачное окно без рамки на весь монитор (`region.html`), пользователь тянет прямоугольник мышью, Enter/отпускание подтверждает, Esc отменяет; координаты в физических пикселях монитора.
  - `pick_folder() -> Option<PathBuf>` (плагин dialog).
  - `memory_estimate(fps: u32, pre_secs: u32) -> u64` — по самому большому монитору.

Экран (простой HTML, без фреймворка):
```
┌ Screen Record — настройки ─────────────────────────┐
│ Пресеты                         [+ Окно][+ Область][+ Монитор] │
│ ● Браузер — проект   окно: chrome.exe / «проект»  [Изм][Удал] │
│ ○ Монитор 1          монитор: DISPLAY1 2560×1440  [Изм][Удал] │
│ Запас до: [60] с   после: [60] с   (~45 МБ памяти)            │
│ Кадров/с: [30]   [x] Записывать курсор                       │
│ Папка: C:\Users\…\Videos\ScreenRecord   [Выбрать…]           │
│ Хоткеи: старт [Ctrl+Shift+F9] стоп [Ctrl+Shift+F10]          │
│         след. пресет [Ctrl+Shift+F11]   ⚠ занят другой программой │
│ [x] Запускать вместе с Windows                    [Сохранить] │
└──────────────────────────────────────────────────────────────┘
```
- «+ Окно»: список открытых окон (программа + заголовок) → выбор → поля «Название пресета», «Программа» (только чтение), «Часть заголовка» (подставлено `suggest_title_part`, редактируемо) + живая подсказка «Сейчас подходит окон: N» (через `list_windows` + `match_window` на стороне Rust — добавить команду `count_matches(exe, title) -> usize`).
- Поле хоткея: фокус → «Нажмите сочетание…», следующее нажатие с модификатором записывается в формате плагина.
- Валидация (ошибки `SettingsError`) показывается под полями; во время записи кнопка «Сохранить» неактивна.

- [ ] **Step 1: Ручная проверка через `cargo tauri dev`**: создать пресет-окно для двух окон Chrome с разными профилями — подсказка показывает 2, после уточнения заголовка — 1; создать пресет-область, выделить прямоугольник, записать — в ролике ровно эта область; монитор-пресет пишет весь монитор; занять `Ctrl+Shift+F9` другой программой → предупреждение; поменять N на 300 → оценка памяти обновилась.
- [ ] **Step 2: Commit** — `feat(app): settings window and region picker`

---

### Task 16: Установщик и приёмочная проверка

**Files:**
- Modify: `app/src-tauri/tauri.conf.json` (bundle: `nsis`, иконки, `identifier: "com.screenrecord.app"`, productName `Screen Record`)
- Create: `docs/acceptance.md` (чек-лист ниже с отметками результата)

- [ ] **Step 1: `cargo tauri build`** → `app/src-tauri/target/release/bundle/nsis/*-setup.exe`. Установить, запустить из меню «Пуск»; тосты показываются от имени «Screen Record» (AppUserModelID установщика).
- [ ] **Step 2: Приёмка по спецификации** (записать итог в `docs/acceptance.md`):
  - перекрытое другим окном окно пишется нормально;
  - свёрнутое — тост, последний кадр;
  - закрытое во время записи — файл сохранён, тост; открыть окно снова — тост «нашёл окно»;
  - ресайз вне записи — тост, следующий ролик в новом размере без полей; ресайз во время записи — поля;
  - переезд окна на другой монитор (если есть второй) — запись продолжается;
  - браузер: переключение вкладок не влияет на привязку;
  - N=0 — в Диспетчере задач нет нагрузки в простое; N=60 — CPU в простое на статичном окне записать в отчёт;
  - ролик открывается в «Кино и ТВ» и Edge; аварийное завершение процесса посреди записи — файл открывается;
  - автозапуск, второй экземпляр, смена пресета хоткеем и из трея, запрет смены во время записи.
- [ ] **Step 3: Commit** — `chore: installer and acceptance checklist`
