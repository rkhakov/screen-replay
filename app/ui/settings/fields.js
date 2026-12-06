// Sections Recording, Indicators, Hotkeys and General: rendering the
// working copy into the controls and taking edits back. Field errors are
// kept as {key, args} so they can be shown again in another language.
'use strict';

const NUMBERS = [
  // input id, settings key, field, min, max, message key (as the Rust side says)
  ['pre', 'pre_roll_secs', 'pre_roll', 0, 300, 'error.pre_roll_range'],
  ['post', 'post_roll_secs', 'post_roll', 0, 300, 'error.post_roll_range'],
  ['fps', 'fps', 'fps', 1, 60, 'error.fps_range'],
];

const CORNER_NAMES = {
  top_left: 'ui.corner.top_left',
  top_right: 'ui.corner.top_right',
  bottom_left: 'ui.corner.bottom_left',
  bottom_right: 'ui.corner.bottom_right',
};

// ---------- hotkeys ----------

const Hotkeys = (() => {
  const FIELDS = { 'hk-start': 'start', 'hk-stop': 'stop', 'hk-next': 'next_preset' };
  const MODIFIER_CODES = new Set([
    'ControlLeft', 'ControlRight', 'ShiftLeft', 'ShiftRight',
    'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight', 'OSLeft', 'OSRight',
  ]);
  const IS_MAC = navigator.userAgent.includes('Mac');
  // Display only: the stored strings keep the plugin's names (Super, Alt).
  const MAC_LABELS = { Super: 'Cmd', Alt: 'Option' };
  // A settings file from a Mac stores Cmd, which is the Windows key here.
  const PC_LABELS = { Cmd: 'Super', Command: 'Super', Option: 'Alt' };
  let draft = {}; // what the fields show, possibly invalid

  /** The hotkey as shown in a field: Cmd/Option on a Mac, Super/Alt elsewhere. */
  function label(hotkey) {
    const names = IS_MAC ? MAC_LABELS : PC_LABELS;
    const key = (p) => names[p] || names[p.charAt(0).toUpperCase() + p.slice(1).toLowerCase()] || p;
    return hotkey.split('+').map(key).join('+');
  }

  function render() {
    draft = { ...app.settings.hotkeys };
    for (const [id, key] of Object.entries(FIELDS)) $(id).value = label(draft[key]);
    renderWarnings();
  }

  function renderWarnings() {
    for (const [id, key] of Object.entries(FIELDS)) {
      const value = draft[key] || '';
      const warn = document.querySelector(`.hk-warn[data-for="${id}"]`);
      warn.textContent = '';
      warn.classList.remove('warn');
      let text = '';
      if (app.hotkeyStatus.invalid.some((k) => sameKeys(k, value))) {
        text = t('ui.hk.invalid');
      } else if (app.hotkeyStatus.busy.some((k) => sameKeys(k, value))) {
        text = t('ui.hk.busy');
        warn.classList.add('warn');
      }
      if (text) warn.append(icon('warn'), el('span', '', text));
    }
    Nav.refreshMarks();
  }

  /** Validates the drafts; valid ones go into the working copy. */
  function collect(errors) {
    const values = Object.values(FIELDS).map((k) => draft[k] || '');
    if (values.some((v) => !v.trim())) {
      errors.hotkeys = [{ key: 'error.empty_hotkey' }];
    } else if (values.some((v, i) => values.slice(i + 1).some((w) => sameKeys(v, w)))) {
      errors.hotkeys = [{ key: 'error.duplicate_hotkeys' }];
    } else {
      app.settings.hotkeys = { ...draft };
    }
  }

  /** Marks the clashing fields (all three when the clash is not visible here). */
  function markInvalid(on) {
    const ids = Object.keys(FIELDS);
    const clash = ids.filter((id) => {
      const v = draft[FIELDS[id]] || '';
      return !v.trim() || ids.some((o) => o !== id && sameKeys(v, draft[FIELDS[o]] || ''));
    });
    const marked = on ? (clash.length ? clash : ids) : [];
    for (const id of ids) {
      if (marked.includes(id)) $(id).setAttribute('aria-invalid', 'true');
      else $(id).removeAttribute('aria-invalid');
    }
  }

  // KeyboardEvent.code -> key name of the global-shortcut plugin.
  function keyName(code) {
    if (/^Key[A-Z]$/.test(code)) return code.slice(3);
    if (/^Digit\d$/.test(code)) return code.slice(5);
    return code; // F9, Space, ArrowUp, Numpad1, Minus, ... are accepted as is
  }

  function setup(input) {
    const key = FIELDS[input.id];
    input.addEventListener('focus', () => {
      input.value = '';
      input.placeholder = t('ui.hk.press');
    });
    input.addEventListener('blur', () => {
      input.value = label(draft[key]);
      input.placeholder = '';
    });
    input.addEventListener('keydown', (e) => {
      if (e.code === 'Tab' && !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey) return;
      e.preventDefault();
      if (e.code === 'Escape') {
        input.blur();
        return;
      }
      if (MODIFIER_CODES.has(e.code) || !e.code || e.code === 'Unidentified') return;
      const mods = [];
      if (e.ctrlKey) mods.push('Ctrl');
      if (e.altKey) mods.push('Alt');
      if (e.shiftKey) mods.push('Shift');
      if (e.metaKey) mods.push(IS_MAC ? 'Cmd' : 'Super');
      if (!mods.length) return; // a modifier is required
      draft[key] = [...mods, keyName(e.code)].join('+');
      document.querySelector(`.hk-warn[data-for="${input.id}"]`).textContent = '';
      input.blur();
      Autosave.schedule('engine');
    });
  }

  function init() {
    for (const id of Object.keys(FIELDS)) setup($(id));
  }

  /** Texts in the current language; the drafts stay as they are. */
  function relabel() {
    renderWarnings();
    const focused = document.activeElement;
    if (focused && FIELDS[focused.id]) focused.placeholder = t('ui.hk.press');
  }

  return { init, render, relabel, renderWarnings, collect, markInvalid };
})();

// ---------- all other fields ----------

const Fields = (() => {
  function render() {
    const s = app.settings;
    for (const [id, key] of NUMBERS) $(id).value = s[key];
    $('cursor').checked = s.capture_cursor;
    renderDir();
    $('autostart').checked = s.autostart;
    Hotkeys.render();
    renderIndication();
    for (const r of document.querySelectorAll('input[name="theme"]')) r.checked = r.value === s.theme;
    renderLanguage();
    updateMemory();
  }

  function renderLanguage() {
    for (const r of document.querySelectorAll('input[name="language"]')) {
      r.checked = r.value === app.settings.language;
    }
  }

  /**
   * Texts made here, in the current language. The controls keep what they
   * show, typed but unsaved values included.
   */
  function relabel() {
    renderIndication();
    Hotkeys.relabel();
    updateMemory();
  }

  function renderDir() {
    $('dir').textContent = app.settings.output_dir;
    $('dir').title = app.settings.output_dir;
  }

  function renderIndication() {
    const ind = app.settings.indication;
    $('overlay').checked = ind.overlay;
    $('notify-start').checked = ind.notify_start;
    $('notify-stop').checked = ind.notify_stop;
    $('notify-saved').checked = ind.notify_saved;
    $('sounds').checked = ind.sounds;
    for (const r of document.querySelectorAll('input[name="corner"]')) {
      r.checked = r.value === ind.overlay_corner;
      r.disabled = !ind.overlay;
    }
    $('corner-row').classList.toggle('is-off', !ind.overlay);
    $('corner').title = ind.overlay ? '' : t('ui.ind.corner_off');
    $('corner-hint').textContent = ind.overlay
      ? t('ui.ind.corner_hint', { corner: t(CORNER_NAMES[ind.overlay_corner]) })
      : t('ui.ind.corner_off');
  }

  /**
   * Validates the typed values; valid ones go into the working copy, invalid
   * ones keep its last valid value. Returns the errors by field.
   */
  function collect() {
    const errors = {};
    for (const [id, key, field, min, max, message] of NUMBERS) {
      const v = intValue($(id));
      if (v === null || v < min || v > max) errors[field] = [{ key: message }];
      else app.settings[key] = v;
    }
    Hotkeys.collect(errors);
    return errors;
  }

  // ---- memory estimate ----

  let memoryTimer = null;
  let memorySeq = 0;
  function updateMemory() {
    clearTimeout(memoryTimer);
    memoryTimer = setTimeout(async () => {
      const fps = intValue($('fps'));
      const pre = intValue($('pre'));
      const mem = $('mem');
      if (fps === null || pre === null || fps < 1 || fps > 60 || pre > 300) {
        mem.textContent = t('ui.memory.invalid');
        return;
      }
      if (pre === 0) {
        mem.textContent = t('ui.memory.off');
        return;
      }
      const seq = ++memorySeq;
      const bytes = await invoke('memory_estimate', { fps, preSecs: pre });
      if (seq !== memorySeq) return;
      const mb = Math.max(1, Math.round(bytes / (1024 * 1024)));
      mem.textContent = t('ui.memory.estimate', { mb });
    }, 150);
  }

  // ---- wiring ----

  function stepBy(input, delta) {
    const min = Number(input.dataset.min);
    const max = Number(input.dataset.max);
    const v = intValue(input);
    const base = v === null ? min : v;
    input.value = Math.min(max, Math.max(min, base + delta));
    input.dispatchEvent(new Event('input', { bubbles: true }));
  }

  function setIndication(key, value) {
    app.settings.indication[key] = value;
    renderIndication();
    Autosave.schedule('ui');
  }

  function init() {
    Hotkeys.init();

    for (const b of document.querySelectorAll('.step')) {
      b.addEventListener('click', () => stepBy($(b.dataset.for), Number(b.dataset.delta)));
    }
    for (const [id] of NUMBERS) {
      const input = $(id);
      input.addEventListener('input', () => {
        if (id !== 'post') updateMemory();
        Autosave.schedule('engine');
      });
      input.addEventListener('keydown', (e) => {
        const delta = { ArrowUp: 1, ArrowDown: -1, PageUp: 10, PageDown: -10 }[e.key];
        if (delta) {
          e.preventDefault();
          stepBy(input, delta);
        }
      });
    }
    $('cursor').addEventListener('change', (e) => {
      app.settings.capture_cursor = e.target.checked;
      Autosave.schedule('engine');
    });
    $('autostart').addEventListener('change', (e) => {
      app.settings.autostart = e.target.checked;
      Autosave.schedule('engine');
    });
    $('pick-dir').addEventListener('click', async () => {
      const dir = await invoke('pick_folder');
      if (dir) {
        app.settings.output_dir = dir;
        renderDir();
        Autosave.now('engine');
      }
    });

    $('overlay').addEventListener('change', (e) => setIndication('overlay', e.target.checked));
    $('notify-start').addEventListener('change', (e) => setIndication('notify_start', e.target.checked));
    $('notify-stop').addEventListener('change', (e) => setIndication('notify_stop', e.target.checked));
    $('notify-saved').addEventListener('change', (e) => setIndication('notify_saved', e.target.checked));
    $('sounds').addEventListener('change', (e) => setIndication('sounds', e.target.checked));
    for (const r of document.querySelectorAll('input[name="corner"]')) {
      r.addEventListener('change', () => setIndication('overlay_corner', r.value));
    }
    for (const r of document.querySelectorAll('input[name="theme"]')) {
      r.addEventListener('change', () => {
        app.settings.theme = r.value;
        PageTheme.set(r.value);
        Autosave.schedule('ui');
      });
    }
    // The texts follow once the Rust side has switched (language-changed).
    for (const r of document.querySelectorAll('input[name="language"]')) {
      r.addEventListener('change', () => {
        app.settings.language = r.value;
        Autosave.schedule('ui');
      });
    }

    $('open-log').addEventListener('click', () => {
      invoke('open_log_folder')
        .then(() => { $('log-err').textContent = ''; })
        .catch((e) => { $('log-err').textContent = String(e); });
    });
  }

  return { init, render, relabel, collect };
})();
