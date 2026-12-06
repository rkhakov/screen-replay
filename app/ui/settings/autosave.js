// Autosave: two independent channels with a ~400 ms debounce.
//   engine — the recording settings, through `save_settings` (refused while
//            recording, so held until the recording ends);
//   ui     — indication, theme and language, through `save_ui_settings`
//            (always live).
// An invalid field is never sent: the working copy keeps its last valid
// value, the field is marked, and everything else is saved.
'use strict';

/**
 * Field errors, by field (pre_roll, post_roll, fps, hotkeys, presets): a list
 * of {key, args} each, or {message} for a text without a key.
 */
const FieldErrors = (() => {
  const INPUTS = { pre_roll: ['pre'], post_roll: ['post'], fps: ['fps'] };
  let current = {};

  function text(list) {
    return (list || []).map((e) => (e.key ? t(e.key, e.args) : e.message)).join(' ');
  }

  function show(errors) {
    current = errors;
    document.querySelectorAll('.err[data-field]').forEach((e) => {
      e.textContent = text(errors[e.dataset.field]);
    });
    for (const [field, ids] of Object.entries(INPUTS)) {
      for (const id of ids) {
        if (errors[field]) $(id).setAttribute('aria-invalid', 'true');
        else $(id).removeAttribute('aria-invalid');
      }
    }
    Hotkeys.markInvalid(Boolean(errors.hotkeys));
    Nav.refreshMarks();
  }

  return {
    show,
    get: () => current,
    any: () => Object.keys(current).length > 0,
  };
})();

const Autosave = (() => {
  const DELAY = 400;
  const STATUS = {
    idle: [null, 'ui.status.idle'],
    saving: ['sync', 'ui.status.saving'],
    held: ['info', 'ui.status.held'],
    saved: ['check', 'ui.status.saved'],
    error: ['alert', 'ui.status.error'],
  };
  let failMessage = ''; // a general (not per-field) failure, shown as is

  const channels = {
    engine: { save: saveEngine, timer: null, running: null, again: false, state: 'idle' },
    ui: { save: saveUi, timer: null, running: null, again: false, state: 'idle' },
  };

  function schedule(name) {
    const c = channels[name];
    clearTimeout(c.timer);
    c.state = 'pending';
    c.timer = setTimeout(() => run(name), DELAY);
    render();
  }

  /** Saves now (preset changes); resolves when done. */
  function now(name) {
    clearTimeout(channels[name].timer);
    return run(name);
  }

  async function run(name) {
    const c = channels[name];
    c.timer = null;
    if (c.running) {
      c.again = true;
      return c.running;
    }
    c.state = 'saving';
    render();
    c.running = (async () => {
      try {
        c.state = await c.save();
      } catch (e) {
        console.error(`${name} save failed`, e);
        failMessage = String(e && e.message ? e.message : e);
        c.state = 'error';
      }
      c.running = null;
      if (c.again) {
        c.again = false;
        await run(name);
      }
      render();
    })();
    return c.running;
  }

  /** Waits for every scheduled or running save. */
  async function flush() {
    for (const [name, c] of Object.entries(channels)) {
      if (c.timer) await now(name);
      else if (c.running) await c.running;
    }
  }

  /** The recording ended: send what was held back. */
  function resume() {
    if (channels.engine.state === 'held') schedule('engine');
  }

  /** Whether an engine edit waits for the recording to end. */
  function held() {
    return channels.engine.state === 'held';
  }

  /** Back to idle; a held engine edit stays held when `keepHeld`. */
  function reset(keepHeld) {
    for (const [name, c] of Object.entries(channels)) {
      clearTimeout(c.timer);
      c.timer = null;
      if (!(keepHeld && name === 'engine' && c.state === 'held')) c.state = 'idle';
    }
    failMessage = '';
    render();
  }

  // ---- engine channel ----

  const REVERTIBLE = {
    pre_roll: 'pre_roll_secs',
    post_roll: 'post_roll_secs',
    fps: 'fps',
    hotkeys: 'hotkeys',
  };

  async function saveEngine() {
    failMessage = '';
    // Into the working copy first, so a held edit survives a reload.
    const errors = Fields.collect(); // updates app.settings with valid values
    if (app.recording) {
      FieldErrors.show(errors);
      return 'held';
    }
    let s = clone(app.settings);
    for (let attempt = 0; ; attempt++) {
      try {
        app.hotkeyStatus = await invoke('save_settings', { s });
        app.saved = s;
        break;
      } catch (e) {
        // Refused for a recording this window may not have heard of yet.
        if (app.recording || (e && e.recording)) return 'held';
        const fields = e && Array.isArray(e.fields) ? e.fields : [];
        if (!fields.length) {
          failMessage = e && e.message ? e.message : String(e);
          FieldErrors.show(errors);
          return 'error';
        }
        for (const f of fields) {
          errors[f.field] = [...(errors[f.field] || []), { key: f.key, args: f.args, message: f.message }];
        }
        // Keep the last accepted value of each rejected field and save the
        // rest; preset errors cannot be fixed that way.
        const keys = fields.map((f) => REVERTIBLE[f.field]);
        if (attempt > 0 || keys.some((k) => !k)) {
          FieldErrors.show(errors);
          return 'error';
        }
        for (const k of keys) {
          s[k] = clone(app.saved[k]);
          app.settings[k] = clone(app.saved[k]);
        }
      }
    }
    // The Rust side may have fixed the active preset (deleted one).
    const fresh = await invoke('get_settings');
    if (fresh.active_preset !== app.settings.active_preset) {
      app.settings.active_preset = fresh.active_preset;
      app.saved.active_preset = fresh.active_preset;
      Presets.render();
    }
    Hotkeys.renderWarnings();
    FieldErrors.show(errors);
    return Object.keys(errors).length ? 'error' : 'saved';
  }

  // ---- ui channel ----

  async function saveUi() {
    const { indication, theme, language } = app.settings;
    try {
      await invoke('save_ui_settings', { indication, theme, language });
    } catch (e) {
      failMessage = String(e);
      return 'error';
    }
    if (app.saved) {
      app.saved.indication = clone(indication);
      app.saved.theme = theme;
      app.saved.language = language;
    }
    return 'saved';
  }

  // ---- status ----

  function render() {
    const states = Object.values(channels).map((c) => c.state);
    let kind = 'idle';
    if (states.includes('error')) kind = 'error';
    else if (states.includes('pending') || states.includes('saving')) kind = 'saving';
    else if (states.includes('held')) kind = 'held';
    else if (states.includes('saved')) kind = 'saved';

    const [ic, key] = STATUS[kind];
    const btn = $('status');
    btn.dataset.kind = kind;
    const showFail = kind === 'error' && failMessage && !FieldErrors.any();
    $('status-text').textContent = t(showFail ? 'ui.status.save_failed' : key);
    btn.title = showFail ? failMessage : '';
    if (ic) btn.querySelector('use').setAttribute('href', `#i-${ic}`);
  }

  return { schedule, now, flush, resume, held, reset, render };
})();
