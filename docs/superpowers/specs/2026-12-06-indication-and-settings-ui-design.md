# Recording indication and a new settings window — design

Date: 2026-12-06. Builds on `docs/superpowers/specs/2026-12-05-screen-record-design.md` (anything not stated here stays as it is there).

## Why

The user presses a hotkey and cannot tell whether recording is running. It is equally unclear whether it has finished or is still writing the post-roll tail. Today only the tray icon shows recording, and Windows often hides it. The toast arrives only after saving. The tail is not shown at all.

Second: the settings window looks too plain and is not very clear. It needs a modern, intuitive look.

**Success:** at any moment one glance is enough to understand the state: "recording", "finishing, N s left" or "saved". The user decides which of these channels to use. The settings look like a modern Windows 11 app.

**Anti-goals:**
- The indicator ends up in the video.
- The indicator gets in the way (grabs clicks or focus).
- The user has to open the settings to understand the state.
- Settings changes are lost.

## What we build

### 1. On-screen pill (indicator)
A small separate "pill" window:
- **Recording:** `● REC 00:12`, red. The timer counts time since "start" was pressed. The pre-roll time is not included.
- **Tail:** `⏳ Finishing… 0:45`, yellow, counting down from `post_roll_secs`. If the tail ends earlier (for example, frames stopped arriving), the pill simply moves on to the next state.
- **Saved:** `✓ Saved`, green. Stays for 2 s, then hides.
- **Save error:** on `SaveFailed`, `RecordingInterrupted`, `NoFrames` or `EncoderFailed` the pill hides at once. A toast reports the error: errors are always shown, regardless of settings.
- In all other states there is no pill.

Window properties:
- Borderless, always on top, not on the taskbar.
- Takes no focus, clicks pass through it.
- Excluded from screen capture via `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`. That is why it is not in region and monitor recordings. If Windows does not support this flag (older than Windows 10 2004), the pill is not shown and a line is written to the log.
- Placed in the chosen corner (↖ ↗ ↙ ↘, default ↗) of the work area of the monitor that holds the recording target. For a window that is the monitor containing the window's center; for a region and a monitor, their own monitor. The inset is 16 px, DPI-aware. If the monitor cannot be determined, the primary one is used.
- Its size adapts to DPI.

### 2. Notifications (toasts)
- "Recording started" at start.
- On stop with a tail: "Stopped — finishing for N more s". If N = 0, there is no such toast.
- "Recording saved: …" — as now, clicking it opens File Explorer.

Each of the three toasts can be switched on and off separately. All other notifications (errors, "window minimized", presets) are always shown, as now.

### 3. Sound
A short beep at start (rising) and at stop (falling). The sounds are built-in WAV files in the app resources, played asynchronously. There is one switch, off by default. If the tail N > 0, the stop sound plays when "stop" is pressed, not when saving happens.

### 4. Tray icon — three states
- Idle — the normal icon.
- Recording — red, as now.
- Writing the tail — a new yellow one.

The tray menu has a status line for the tail: "Finishing…".

### 5. Theme
The "Theme" setting: System (default) / Light / Dark. It applies to the settings window and to the region selection overlay. "System" follows the Windows theme and switches live. The pill's colors do not depend on the theme: red, yellow and green are clearly visible on any background.

### 6. New settings window
Windows 11 style: a side menu, with cards with switches on the right. Segoe UI Variable / Segoe UI font, no external resources, CSP as now.

Sections:
- **Presets.** Preset cards:
  - the card has a type icon (window / region / monitor), a name, a target description and an "Active" badge;
  - actions: "Make active", "Edit", "Delete";
  - an "Add" button with a type choice;
  - the preset editor is the same dialog, restyled.
- **Recording.** Pre-roll and post-roll (s), memory estimate, frames/s, cursor, folder.
- **Indication.**
  - Pill: on/off and corner.
  - Three toasts — one switch for each.
  - Sound.
- **Hotkeys.** Three combination capture fields and an "in use" warning.
- **General.** Theme, autostart, the log path with an "Open folder" button.

Behavior:
- **Autosave** instead of a "Save" button:
  - changes are saved about 400 ms after the last edit;
  - at the bottom of the side menu a status "Saved ✓" / "Saving…" / "Some settings have errors";
  - an invalid value is highlighted at its field with an error text and is not saved, the other fields are saved.
  - Presets are saved right after "OK" in the editor or after deletion (deletion asks for confirmation).
- **During recording** everything that is locked now stays locked, with the banner "Recording in progress — changes are unavailable until it ends". The "Indication" section and "General" → "Theme" stay available: they do not touch the recording engine.
- The window must not "jump" in height when switching sections: a fixed minimum size, and the section content scrolls.

## New settings (settings.json, with defaults — old files load without errors)
```
indication: {
  overlay: true,
  overlay_corner: "top_right",   // top_left | top_right | bottom_left | bottom_right
  notify_start: true,
  notify_stop: true,
  notify_saved: true,
  sounds: false
}
theme: "system"                  // system | light | dark
```
The texts of the new notifications live in `sr_core::notices`.

## Approaches considered
- **The pill as a separate Tauri window (webview).** Chosen: it is easy to style consistently, it is transparent, and the capture exclusion is applied to its HWND.
- The pill could be drawn natively (a GDI/Direct2D layered window): lighter on memory, but much more code. Rejected.
- Indication could stay in the tray and toasts only: that does not solve the problem, since the tray icon is often hidden. Rejected.
- **Settings window:** we rejected both a framework (React and the like) and one long page. What remains is plain HTML/CSS/JS with no bundler (a decision from the original spec) and a side menu.

## Left to the builder
Exact layout and icons (inline SVG, no icon fonts from the network), animations (short, honoring `prefers-reduced-motion`), the shape of the sounds, how the app learns the target's monitor (through the engine or by a repeat lookup in sr-win).
