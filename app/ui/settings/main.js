// Settings window: loading, the recording lock, the language, events from
// the Rust side.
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
    // only indication, theme and language (saved live) are taken from the
    // Rust side.
    const held = Autosave.held() && app.settings !== null;
    const { indication, theme, language } = s;
    app.settings = held ? { ...app.settings, indication, theme, language } : s;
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

  /** Shows the permission banner only when the OS denies screen recording. */
  async function refreshPermission() {
    try {
      $('perm-banner').hidden = await invoke('get_capture_permission');
    } catch (e) {
      console.error('get_capture_permission failed', e);
    }
  }

  /**
   * Disables what cannot change during a recording and says why. `rec`
   * false restores the own titles (before they are translated again).
   */
  function applyLock(rec = app.recording) {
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
        h.title = t('ui.locked');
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
    $('status-text').textContent = t('ui.status.load_failed');
    $('status').title = String(err);
  }

  /** On/Off of the switches; drawn by CSS from these attributes. */
  function labelSwitches() {
    for (const s of document.querySelectorAll('.switch-text')) {
      s.dataset.on = t('ui.switch.on');
      s.dataset.off = t('ui.switch.off');
    }
  }

  /**
   * Redraws every text in the new language from the current state. Nothing
   * is reloaded: typed but unsaved values, held edits and an open editor
   * stay as they are.
   */
  function relabel() {
    if (app.settings === null) return; // still loading; it draws in the new language
    applyLock(false);
    applyStatic(document);
    labelSwitches();
    Nav.relabel();
    Fields.relabel();
    FieldErrors.show(FieldErrors.get());
    Autosave.render();
    Presets.render(); // applies the lock again
    Editor.relabel();
  }

  async function init() {
    try {
      await loadStrings();
    } catch (e) {
      console.error('get_strings failed', e); // the English of the page stays
    }
    applyStatic(document);
    labelSwitches();
    onLanguageChanged(relabel);
    Nav.init();
    Fields.init();
    Presets.init();
    $('status').addEventListener('click', () => Nav.showFirstError());
    $('perm-open').addEventListener('click', () => {
      invoke('open_capture_settings')
        .then(() => { $('perm-err').textContent = ''; })
        .catch((e) => { $('perm-err').textContent = String(e); });
    });
    $('perm-restart').addEventListener('click', () => invoke('restart_app'));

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
      refreshPermission();
    });

    loadAll().catch(showError);
    refreshPermission();
  }

  return { init, applyLock };
})();

Main.init();
