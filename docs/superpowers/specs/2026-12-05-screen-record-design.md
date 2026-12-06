# Screen Record — design

Date: 2026-12-05
Status: draft for approval

## 1. Why

A screen recording app for Windows whose main feature is **a time margin before and after**. The user presses the "start" hotkey, and the clip includes N more seconds from *before* the press; the user presses "stop", and recording continues for M more seconds. This way a moment that happened before the user realized they should start recording is not lost.

What gets recorded: mostly browser windows and work programs. Games are not needed.

The user does not plan to edit the code themselves, so the code must be clear and maintainable, but the choice of technology is the developer's.

## 2. Goals, non-goals, anti-goals

**Goals**
- Recording a specific **window** (the main mode), a **screen region** or a **whole monitor** (rare).
- Global, configurable hotkeys: start recording, stop recording, switch to the next preset.
- A configurable margin "before" (N s) and "after" (M s); each can be switched off (0).
- Recording-target presets; exactly one is active; switching from the tray or by hotkey.
- The app lives in the tray and works in the background with minimal load.
- An architecture that allows a later port to macOS.

**Non-goals (for now)**
- Audio (neither system nor microphone).
- macOS (only leave room for it).
- Recording several monitors at once; a region that crosses a monitor boundary.
- Games, exclusive fullscreen mode.
- Clip editing, uploading anywhere, several simultaneous buffers.

**Anti-goals (a failure even if it "works")**
- **Silently recording the wrong window.** If a preset cannot find its window unambiguously, or something changed, tell the user and do not record, rather than guess.
- Noticeable background load on the system while the app just sits in the tray.
- Broken or unplayable files after unexpected events (the window is closed, the size changes).

## 3. Constraints

- Windows 10 version 1903+ and Windows 11 (Windows Graphics Capture, below WGC, is required). Turning off the yellow capture border is available on Windows 11 and Windows 10 20348+; on older versions the border stays, which is acceptable.
- Stack: **Rust + Tauri 2** (chosen by the user).
- Output format: **MP4, H.264**, with no audio track.

## 4. Approaches (considered)

| Approach | Pros | Cons | Result |
|---|---|---|---|
| **Rust + Tauri** | A light background app (~10 MB), ready-made capture crates for Windows (WGC) and macOS (ScreenCaptureKit), tray and global hotkeys in Tauri on both OSes | Rust is harder to edit by hand; encoding through Media Foundation is verbose | **Chosen** — the shortest path to macOS |
| C# / .NET 8 + Avalonia | Convenient access to Windows APIs, Avalonia exists on macOS | Capture on macOS needs a Swift layer, so porting is harder | Rejected |
| C++ / Qt | Full control, a native cross-platform UI | The longest and most expensive path for a small app | Rejected |
| Electron | — | Heavy for a permanent background process, an awkward ring buffer | Dropped |
| ffmpeg gdigrab | — | Does not capture covered windows | Dropped |

## 5. Behavior (decided with the user)

### 5.1 Presets
- A preset describes a recording target. Types: **window**, **region**, **monitor**.
- A window preset stores the **program name** (exe, e.g. `chrome.exe`) and a **part of the window title** (a substring). Several windows of one program are supported: what is chosen is the window, not the application.
- Exactly **one** preset is active. Start/stop always refer to the active one.
- Switching: the tray menu or the "next preset" hotkey (cyclic), with a notification naming the new preset.
- When switching, the background buffer is **reset** (the "before" margin is gathered anew).
- During a recording (including the "tail") preset switching **does not work** (with a notification).

### 5.2 Window lookup
- Done when a preset is activated (app start, switching).
- Exactly one match (the exe matches, the title contains the substring, case-insensitive) → the window is bound and the buffer starts.
- Zero or more than one match → **guess nothing**: the notification "Preset "…" did not find its window — set it up again"; the "start" hotkey does not record but repeats the notification.
- Once bound, the window is tracked by its handle (HWND) until the end of the session; a title change (for example, switching browser tabs) does **not** count as a change.
- When creating a preset the user picks the window from the list of open windows; the title substring is filled in automatically and can be edited by hand (to keep the stable part).
- *(Developer's decision)* **Repeated lookup.** While a preset is in the "window not found" state (the app started before the browser, the window was closed and opened again), the app watches for windows appearing/being renamed through Windows system events (a WinEvent hook, no polling) and binds automatically as soon as there is exactly one match, with the notification "Preset "…" found the window". Pressing "start" in this state also repeats the lookup. The "do not guess" rule stays: with several matches there is no binding.

### 5.3 Background buffer and recording
- While a preset is active and its target is found, the app continuously records the target into an **in-memory ring buffer** of already encoded fragments (split at keyframes, an interval of ~1 s).
- The accuracy of the "before" margin is up to the keyframe interval (with N=60 it comes out at 60–61 s). The user is aware of this.
- "Start": the buffer content becomes the beginning of the clip, then recording goes **straight to disk** (the recording length is not limited by memory).
- "Stop": recording continues for M more seconds, then the file is finalized.
- If N = 0 the buffer is not kept at all (zero background load); if M = 0 recording ends at once.
- The "before" and "after" margins are **common settings** for all presets. *(Developer's decision)* The maximum of each is 300 s; the settings show an approximate amount of memory for the buffer.
- *(Developer's decision)* **The buffer is not interrupted by recording.** One encoding thread feeds both the ring buffer and the disk recording at once. So "start" right after the previous clip is saved gives the full N seconds again (they may overlap with the end of the previous clip).
- *(Developer's decision)* **Crash resilience.** Disk recording uses the fragmented MP4 format: if the app crashes, power is cut or the machine sleeps, the file stays playable and at most the last 1–2 s are lost.

### 5.4 Edge cases
- **The window is covered by another window** — recording continues normally (WGC delivers the window's content).
- **The window is minimized** — the last frame goes into the clip; the notification "Window minimized — it is not visible in the recording".
- **The window is closed** — if a recording is running it is saved; the buffer stops; a notification. The preset moves to the "window not found" state.
- **Menus, drop-downs, tooltips, popup dialogs** — in "window" mode they are **not** included in the recording (they are separate system windows). User's decision: this is by design — the "window" mode records strictly the chosen window. Whoever needs "as on screen" uses the "region"/"monitor" mode.
- **The window was resized during recording** — the clip size is fixed; new frames are fitted into it keeping their proportions (black padding).
- *(Developer's decision)* **The window was resized outside a recording** — once the size has settled (~2 s with no changes), the buffer restarts for the new size; the accumulated "before" margin is lost and gathered anew, with the notification "The window size changed — the "before" margin is being gathered again". Otherwise a clip started an hour after a resize would be padded all over.
- **The window moved to another monitor** — capture continues.

### 5.5 Saving
- The folder is in the settings, by default `%USERPROFILE%\Videos\ScreenRecord`.
- Name: `<preset name>_YYYY-MM-DD_HH-MM-SS.mp4` (the time "start" was pressed).
- After saving, a Windows notification; clicking it opens File Explorer with the file selected.

### 5.6 Quality
- 30 frames/s by default, configurable (up to 60).
- H.264 encoding in hardware (on the graphics card); if unavailable, the Media Foundation software encoder.
- The cursor is recorded by default and can be turned off in the settings.

## 6. Architecture (developer's decisions, can be revisited)

### 6.1 Modules
Platform-dependent code is isolated behind traits, so that a port to macOS comes down to new implementations.

- `capture` — the trait `CaptureSource` (BGRA frames/textures plus events: minimized, closed, resized). The Windows implementation uses WGC (the `windows-capture` crate or the `windows` crate directly).
- `encoder` — the trait `VideoEncoder`: frames → encoded H.264 samples with timestamps. The Windows implementation uses Media Foundation (a hardware MFT, with a software fallback).
- `ringbuffer` — a ring buffer of encoded groups of pictures (GOPs), trimmed to duration N. Platform-independent, covered by tests.
- `muxer` — writes fragmented MP4 (fMP4) from H.264 samples, platform-independent (a ready crate or a custom writer, at the developer's choice). Requirement: the file plays in the standard Windows player and in a browser and stays playable after an abnormal termination.
- `recorder` — a state machine: `Idle → Buffering → Recording → Tail → Saving → Buffering`, plus `TargetNotFound`. Platform-independent, covered by tests.
- `frame_pacer` — WGC delivers frames only on changes; this module gives the encoder a constant FPS by repeating the last frame.
- `presets` — the preset model, window lookup (matching is extracted into a pure function testable without the OS), enumeration of windows/monitors (the platform part).
- `hotkeys`, `tray`, `notifications` — through Tauri plugins (`global-shortcut`, the tray API, `notification`). A notification with a "open folder" click may need Windows-specific code.
- `settings` — JSON in `%APPDATA%\ScreenRecord\settings.json`.
- UI (the settings window) — a web page in Tauri: the preset list, creation/editing, hotkeys, N/M, FPS, cursor, folder.

### 6.2 Region and monitor
- A monitor is a WGC monitor capture.
- A region is a monitor capture plus a crop to a rectangle. The region is chosen with a semi-transparent overlay over the monitor (a mouse selection). It is stored as a monitor identifier plus a rectangle.
- If the preset's monitor is not found or its resolution changed, the same rule applies as for windows: a notification and "set it up again".

### 6.3 Other
- One copy of the app (single instance).
- If a hotkey could not be registered (taken by another program), report it in the settings window.
- Pressing "start" during a recording/tail and "stop" outside a recording are ignored.
- Autostart with Windows is an option in the settings, off by default.
- The installer is built with the Tauri bundler (NSIS); code signing is not required at this stage.

## 7. Resource estimate
- A 60 s buffer at 1080p/30fps ≈ 6–8 Mbit/s → ~50–60 MB of memory.
- Hardware encoding: background CPU load is a few percent.

## 8. Testing
- Unit tests: the ring buffer (trimming by duration, alignment to keyframes), the `recorder` state machine, window matching, file naming, settings serialization.
- Manual checks on real Windows: covering, minimizing, closing the window, resizing, moving to another monitor, N/M = 0, playing the result.

## 9. Left to the developer
- The specific crates for WGC and MP4 muxing.
- The default bitrate, the keyframe interval (≤ 1–2 s).
- The look of the settings window and of the region selection overlay.
- Default hotkeys (they must not conflict with common combinations).
