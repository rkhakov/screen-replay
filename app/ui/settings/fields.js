// Sections «Запись», «Индикация», «Хоткеи» and «Общие»: rendering the
// working copy into the controls and taking edits back.
'use strict';

const NUMBERS = [
  // input id, settings key, field, min, max, message (as the Rust side says)
  ['pre', 'pre_roll_secs', 'pre_roll', 0, 300, 'Запас «до» должен быть от 0 до 300 секунд'],
  ['post', 'post_roll_secs', 'post_roll', 0, 300, 'Запас «после» должен быть от 0 до 300 секунд'],
  ['fps', 'fps', 'fps', 1, 60, 'Частота кадров должна быть от 1 до 60'],
];

const CORNER_NAMES = {
  top_left: 'Слева вверху',
  top_right: 'Справа вверху',
  bottom_left: 'Слева внизу',
  bottom_right: 'Справа внизу',
};

// ---------- hotkeys ----------

const Hotkeys = (() => {
  const FIELDS = { 'hk-start': 'start', 'hk-stop': 'stop', 'hk-next': 'next_preset' };
  const MODIFIER_CODES = new Set([
    'ControlLeft', 'ControlRight', 'ShiftLeft', 'ShiftRight',
    'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight', 'OSLeft', 'OSRight',
  ]);
  let draft = {}; // what the fields show, possibly invalid

  function render() {
    draft = { ...app.settings.hotkeys };
    for (const [id, key] of Object.entries(FIELDS)) $(id).value = draft[key];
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
        text = 'Windows не принимает это сочетание — выберите другое';
      } else if (app.hotkeyStatus.busy.some((k) => sameKeys(k, value))) {
        text = 'Занято другой программой — выберите другое сочетание';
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
      errors.hotkeys = 'Сочетание клавиш не может быть пустым';
    } else if (values.some((v, i) => values.slice(i + 1).some((w) => sameKeys(v, w)))) {
      errors.hotkeys = 'Сочетания клавиш должны различаться';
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
      input.placeholder = 'Нажмите сочетание…';
    });
    input.addEventListener('blur', () => {
      input.value = draft[key];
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
      if (e.metaKey) mods.push('Super');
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

  return { init, render, renderWarnings, collect, markInvalid };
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
    $('corner').title = ind.overlay ? '' : 'Включите плашку, чтобы выбрать угол';
    $('corner-hint').textContent = ind.overlay
      ? `${CORNER_NAMES[ind.overlay_corner]}, на мониторе, который записывается`
      : 'Включите плашку, чтобы выбрать угол';
  }

  /**
   * Validates the typed values; valid ones go into the working copy, invalid
   * ones keep its last valid value. Returns the errors by field.
   */
  function collect() {
    const errors = {};
    for (const [id, key, field, min, max, message] of NUMBERS) {
      const v = intValue($(id));
      if (v === null || v < min || v > max) errors[field] = message;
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
        mem.textContent = 'Оценка памяти появится, когда числа будут верными';
        return;
      }
      if (pre === 0) {
        mem.textContent = 'Запас «до» выключен — буфер не занимает память';
        return;
      }
      const seq = ++memorySeq;
      const bytes = await invoke('memory_estimate', { fps, preSecs: pre });
      if (seq !== memorySeq) return;
      const mb = Math.max(1, Math.round(bytes / (1024 * 1024)));
      mem.textContent = `Запас «до» держится в оперативной памяти: около ${mb} МБ`;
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

    $('open-log').addEventListener('click', () => {
      invoke('open_log_folder')
        .then(() => { $('log-err').textContent = ''; })
        .catch((e) => { $('log-err').textContent = String(e); });
    });
  }

  return { init, render, collect };
})();
