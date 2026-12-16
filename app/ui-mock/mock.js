// A stand-in for the Rust side, so the settings page runs in a browser:
// window.__TAURI__ with every command the page invokes and the events it
// listens to. Data comes from settings.json and the lists below; texts come
// from locales/*.json. See docs/development.md.
//
// URL parameters: lang=en|ru (for the "System" language), os=windows|macos
// (default macos: picks the <key>@macos texts).
//
// From the browser console: mock.emit('rec-state', true) sends an event,
// mock.calls lists the commands invoked so far.
'use strict';

(() => {
  const params = new URLSearchParams(location.search);
  const os = params.get('os') || 'macos';
  const systemLang = params.get('lang') || 'en';
  const SHOT_DELAY_MS = 300; // thumbnails arrive late, as they do in the app

  const monitors = [
    { device_name: 'AAAA1111-0000-0000-0000-000000000001', label: 'Built-in Retina Display', width: 3024, height: 1964, x: 0, y: 0 },
    { device_name: 'BBBB2222-0000-0000-0000-000000000002', label: 'DELL U2720Q', width: 3840, height: 2160, x: 3024, y: 0 },
    // No snapshot: the card keeps its placeholder.
    { device_name: 'CCCC3333-0000-0000-0000-000000000003', label: 'LG HDR 4K', width: 3840, height: 2160, x: 6864, y: 0 },
  ];

  // `shot`: 'image', 'minimized', or 'none' (the snapshot failed).
  const windows = [
    { id: 101, exe_name: 'Safari', title: 'GitHub — screen-replay', suggested_title: 'GitHub', shot: 'image' },
    { id: 102, exe_name: 'Safari', title: 'Docs — Tauri', suggested_title: 'Docs', shot: 'image' },
    { id: 103, exe_name: 'Terminal', title: 'zsh — 120×40', suggested_title: 'zsh', shot: 'minimized' },
    { id: 104, exe_name: 'Telegram', title: 'Telegram', suggested_title: 'Telegram', shot: 'none' },
  ];

  const state = {
    settings: null,
    recording: false,
    calls: [],
  };

  const listeners = new Map(); // event name -> Set of handlers

  function emit(event, payload) {
    for (const handler of listeners.get(event) || []) handler({ event, payload });
  }

  async function settings() {
    if (!state.settings) {
      state.settings = await (await fetch('/app/ui-mock/settings.json')).json();
    }
    return state.settings;
  }

  const locales = {};
  async function locale(lang) {
    if (!locales[lang]) locales[lang] = await (await fetch(`/locales/${lang}.json`)).json();
    return locales[lang];
  }

  // As `i18n::strings` does: every English key, from the current language
  // then English, a `@macos` override first on macOS.
  async function strings() {
    const s = await settings();
    const lang = s.language === 'system' ? systemLang : s.language;
    const [cur, en] = [await locale(lang), await locale('en')];
    const suffix = os === 'macos' ? '@macos' : null;
    const out = {};
    for (const key of Object.keys(en)) {
      if (key.endsWith('@macos')) continue;
      const over = suffix && (cur[key + suffix] ?? en[key + suffix]);
      out[key] = over ?? cur[key] ?? en[key];
    }
    return { lang, strings: out };
  }

  // A fake screenshot: a gradient with a few "windows" on it.
  function picture(w, h, hue) {
    const canvas = document.createElement('canvas');
    canvas.width = w;
    canvas.height = h;
    const g = canvas.getContext('2d');
    const bg = g.createLinearGradient(0, 0, w, h);
    bg.addColorStop(0, `hsl(${hue} 60% 45%)`);
    bg.addColorStop(1, `hsl(${hue} 40% 15%)`);
    g.fillStyle = bg;
    g.fillRect(0, 0, w, h);
    g.fillStyle = 'rgba(255, 255, 255, 0.85)';
    g.fillRect(w * 0.06, h * 0.1, w * 0.5, h * 0.45);
    g.fillStyle = 'rgba(255, 255, 255, 0.5)';
    g.fillRect(w * 0.45, h * 0.4, w * 0.45, h * 0.45);
    return canvas.toDataURL('image/png');
  }

  function icon(hue) {
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = 32;
    const g = canvas.getContext('2d');
    g.fillStyle = `hsl(${hue} 70% 50%)`;
    g.beginPath();
    g.roundRect(2, 2, 28, 28, 7);
    g.fill();
    return canvas.toDataURL('image/png');
  }

  const later = (value) => new Promise((resolve) => setTimeout(() => resolve(value), SHOT_DELAY_MS));

  const commands = {
    get_settings: async () => structuredClone(await settings()),
    get_strings: strings,
    get_hotkey_status: () => ({ invalid: [], busy: [] }),
    get_state: () => state.recording,
    get_log_path: () => '/Users/me/Library/Application Support/Screen Replay/screen-replay.log',
    get_capture_permission: () => true,
    open_capture_settings: () => null,
    restart_app: () => null,
    open_log_folder: () => null,

    save_settings: ({ s }) => {
      if (state.recording) throw { message: null, fields: [], recording: true };
      state.settings = structuredClone(s);
      return { invalid: [], busy: [] };
    },
    save_ui_settings: async ({ indication, theme, language }) => {
      const s = await settings();
      const changed = s.language !== language;
      Object.assign(s, { indication, theme, language });
      if (changed) emit('language-changed');
      return null;
    },

    list_windows: () => windows.map(({ shot, ...w }) => w),
    window_thumbnail: ({ id }) => {
      const w = windows.find((x) => x.id === id);
      if (!w) return later(null);
      const hue = (id * 67) % 360;
      return later({
        image: w.shot === 'image' ? picture(320, 200, hue) : null,
        icon: icon(hue),
        minimized: w.shot === 'minimized',
      });
    },
    count_matches: ({ exe, title }) => windows.filter(
      (w) => w.exe_name.toLowerCase() === exe.toLowerCase()
        && w.title.toLowerCase().includes(title.toLowerCase()),
    ).length,

    list_monitors: () => monitors,
    monitor_thumbnail: ({ deviceName }) => {
      const i = monitors.findIndex((m) => m.device_name === deviceName);
      if (i < 0 || i === 2) return later(null);
      const m = monitors[i];
      const w = 320;
      return later(picture(w, Math.round((w * m.height) / m.width), 210 + i * 110));
    },
    // Roughly the app's figure for a 4K monitor: about 2 MB per second at 30 fps.
    memory_estimate: ({ fps, preSecs }) => Math.round((fps / 30) * 2_000_000 * preSecs),

    pick_folder: () => '/Users/me/Movies/Clips',
    pick_region: () => ({ x: 200, y: 150, w: 1600, h: 900 }),
  };

  window.__TAURI__ = {
    core: {
      async invoke(cmd, args = {}) {
        state.calls.push({ cmd, args });
        const run = commands[cmd];
        if (!run) throw new Error(`mock: no command ${cmd}`);
        return run(args);
      },
    },
    event: {
      async listen(event, handler) {
        if (!listeners.has(event)) listeners.set(event, new Set());
        listeners.get(event).add(handler);
        return () => listeners.get(event).delete(handler);
      },
    },
  };

  window.mock = {
    emit,
    calls: state.calls,
    setRecording(on) {
      state.recording = on;
      emit('rec-state', on);
    },
  };
})();
