# Window previews in the window picker — short design

Date: 2026-12-06. Builds on `2026-12-05-screen-record-design.md` and `2026-12-06-indication-and-settings-ui-design.md`.

**Why.** In the "Window" preset editor, open windows are chosen from a text list (exe and title). When a program has several windows with similar titles, it is hard to tell by text which one is needed. The user wants to recognize a window by its picture.

**Goal.** One glance at the picker area is enough to find the right window.
**Non-goal:** a live (updating) preview, search or a filter over windows.
**Anti-goals:**
- Snapshots get stored somewhere: on disk, in the log, in settings.json.
- The settings window freezes while windows are being captured.
- The preview gets in the way of choosing a window that could not be captured.

## What we build (approved by the user: option A)
- **Look.** Instead of a list, an area of fixed height (about 3 rows of cards) that scrolls inside. It holds a grid of cards, like Alt+Tab.
- **Card:**
  - a window snapshot (about 240 px wide, the window's proportions, fitted into a 16:10 frame);
  - below it the program icon, the exe name and the title on one line with an ellipsis;
  - the full "exe — title" in a tooltip.
- **Selection** works as now: a click, Enter or space fills in the exe, the title part and the name. The selected card is highlighted. Cards are reachable from the keyboard.
- **Loading.** Cards with a placeholder icon appear first, immediately. Snapshots are filled in one by one, asynchronously, so the window does not freeze.
- Next to the area there is a "Refresh" button: it re-reads the list and the snapshots.
- **If there is no snapshot:**
  - a minimized window → a large program icon and the caption "Minimized" in place of the snapshot;
  - capture failed or the snapshot is entirely black (happens with games and hardware-accelerated windows) → a large icon with no caption.

  Such a window can be selected as usual.
- Snapshots live only in the settings window's memory and vanish when it is closed.

## Approaches
- **A static snapshot (chosen).** Capture each window once via `PrintWindow(PW_RENDERFULLCONTENT)`, scale it down and hand it to the UI as a PNG. Simple, independent of layout, and scrolling and the dialog work as usual.
- **Live DWM thumbnails** (`DwmRegisterThumbnail`, as in Alt+Tab): Windows draws them over our HWND at given coordinates. They would have to be synchronized with scrolling, the dialog and DPI, and a live picture adds almost nothing for choosing a window. Rejected.
- **A snapshot via WGC** (already used for recording): heavier per window and on some systems flashes the yellow capture border. Rejected.

## Decisions for the implementer / mine
- My choice:
  - PNG encoding with the `png` crate, passed to the UI as a data URL;
  - the icon is taken from the window (`WM_GETICON` / window class); if there is none, a common placeholder icon.
- Left to the implementer: the exact card size, the number of columns (by dialog width) and how many snapshots to take in parallel (no more than 2–3 at once).
