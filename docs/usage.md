# Features and behaviour

[Back to README](../README.md)

- **Three kinds of target, saved as presets:** a single window, a screen region, or a whole monitor. Exactly one preset is active. Screen Replay never guesses: if a window preset matches no window, or more than one, it tells you and records nothing.
- **Pre-roll and post-roll:** up to 300 s each, shared by all presets. Set either to 0 to turn it off; with a pre-roll of 0 nothing is captured while you are not recording.
- **Global hotkeys:** start, stop and switch to the next preset (defaults `Ctrl+Shift+F9`, `Ctrl+Shift+F10` and `Ctrl+Shift+F11`; on macOS `Cmd+Shift+F9`, `Cmd+Shift+F10` and `Cmd+Shift+F11`, and on MacBooks the F-keys may need Fn), all configurable. In the hotkey editor on a Mac the Command key is shown as `Cmd` and Alt as `Option`.
- **Recording indicators:** a small on-screen pill shows "REC", the post-roll countdown and "Saved". The pill is excluded from screen capture, so it never ends up in your clips. Optional toast notifications (started, stopping, saved) and optional start/stop sounds. For monitor and region presets the started and stopping toasts are not shown while the pill is on, because they would end up in the recording.
- **Tray icon with three states:** idle, recording, and finishing the tail. The tray menu switches presets and starts or stops recording.
- **Window picker with previews:** when you create a window preset, open windows are shown as a grid of snapshot cards, like Alt+Tab.
- **Themes:** System, Light or Dark, switched live.
- **Languages:** English and Russian, selectable in Settings → General (System, English, Русский). A change applies at once, without a restart.
- **Crash-tolerant files:** clips are written as fragmented MP4, so a crash or power loss leaves a playable file that lacks at most the last second or two.
- Settings changes are saved automatically. Autostart at login is available and off by default.

Screen Replay does not record audio.

## Window presets on macOS

Window presets see the windows of the current Space only. A window on another Space, or an app in full screen, counts as minimized (or as not found) until you switch to its Space.

## Where files go

On Windows, Screen Replay stores its settings in `%APPDATA%\Screen Replay\settings.json` and writes a diagnostic log next to it. Clips go to `%USERPROFILE%\Videos\Screen Replay` by default.

On macOS the settings and the log are in `~/Library/Application Support/Screen Replay`, and clips go to `~/Movies/Screen Replay` by default.
