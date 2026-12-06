// Settings window: loading, the recording lock, events from the Rust side.
'use strict';

const Main = (() => {
  async function loadAll() {
    const [s, status, rec, mons, logPath] = await Promise.all([
      invoke('get_settings'),
      invoke('get_hotkey_status'),
      invoke('get_state'),
      invoke('list_monitors'),
      invoke('get_log_path'),
    ]);
    // An engine edit held for the recording is kept: the working copy stays,
    // only indication and theme (saved live) are taken from the Rust side.
    const held = Autosave.held() && app.settings !== null;
    app.settings = held ? { ...app.settings, indication: s.indication, theme: s.theme } : s;
    app.saved = clone(s);
    app.hotkeyStatus = status;
    app.monitors = mons;
    PageTheme.set(s.theme);
    $('log-path').textContent = logPath;
    $('log-path').title = logPath;
    Autosave.reset(held);
    FieldErrors.show({});
    Fields.render();
    Presets.render();
    setRecording(rec);
  }

  /** Disables what cannot change during a recording and says why. */
  function applyLock() {
    const rec = app.recording;
    const holders = new Set();
    document.querySelectorAll('.lockable').forEach((e) => {
      e.disabled = rec;
      holders.add(e);
      // The row too: a disabled control may get no hover of its own.
      const row = e.closest('.row, .preset');
      if (row) holders.add(row);
    });
    for (const h of holders) {
      if (rec) {
        if (!('title0' in h.dataset)) h.dataset.title0 = h.title;
        h.title = LOCKED_TITLE;
      } else if ('title0' in h.dataset) {
        h.title = h.dataset.title0;
        delete h.dataset.title0;
      }
    }
  }

  function setRecording(rec) {
    const ended = app.recording && !rec;
    app.recording = rec;
    applyLock();
    Nav.refreshBanner();
    if (rec) {
      Editor.close();
      Presets.closeMenu(false);
      if ($('confirm').open) $('confirm').close();
      if (document.activeElement && document.activeElement.classList.contains('hotkey')) {
        document.activeElement.blur();
      }
    }
    if (ended) Autosave.resume();
  }

  function showError(err) {
    console.error(err);
    $('status').dataset.kind = 'error';
    $('status-text').textContent = 'Не удалось загрузить настройки';
    $('status').title = String(err);
  }

  function init() {
    Nav.init();
    Fields.init();
    Presets.init();
    $('status').addEventListener('click', () => Nav.showFirstError());

    listen('rec-state', (e) => setRecording(Boolean(e.payload)));
    listen('active-preset', (e) => {
      const id = e.payload;
      const s = app.settings;
      if (s && (id === null || s.presets.some((p) => p.id === id))) {
        s.active_preset = id;
        if (app.saved) app.saved.active_preset = id;
        Presets.render();
      }
    });
    // Closing the window only hides it; the editor (and its window
    // snapshots) must not stay alive behind it.
    listen('settings-hidden', () => Editor.close());
    listen('settings-shown', async () => {
      Editor.close();
      await Autosave.flush();
      loadAll().catch(showError);
    });

    loadAll().catch(showError);
  }

  return { init, applyLock };
})();

Main.init();
