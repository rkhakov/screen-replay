// Sidebar navigation between the five sections, the recording banner and
// the error / warning dots on the sidebar items.
'use strict';

const Nav = (() => {
  // locked: the section changes engine settings, refused while recording.
  const SECTIONS = {
    presets: { title: 'ui.section.presets', locked: true },
    record: { title: 'ui.section.record', locked: true },
    indication: { title: 'ui.section.indication', locked: false },
    hotkeys: { title: 'ui.section.hotkeys', locked: true },
    general: { title: 'ui.section.general', locked: true },
  };
  const FIELD_SECTION = {
    pre_roll: 'record',
    post_roll: 'record',
    fps: 'record',
    hotkeys: 'hotkeys',
    presets: 'presets',
  };
  let current = 'presets';

  function items() {
    return [...document.querySelectorAll('.nav-item')];
  }

  function show(id) {
    if (!SECTIONS[id]) return;
    current = id;
    for (const b of items()) {
      if (b.dataset.section === id) b.setAttribute('aria-current', 'page');
      else b.removeAttribute('aria-current');
    }
    document.querySelectorAll('.page').forEach((p) => { p.hidden = p.dataset.page !== id; });
    relabel();
    $('add-wrap').hidden = id !== 'presets';
    $('pane').scrollTop = 0;
    refreshBanner();
  }

  /** The page title in the current language. */
  function relabel() {
    $('page-title').textContent = t(SECTIONS[current].title);
  }

  function refreshBanner() {
    $('rec-banner').hidden = !(app.recording && SECTIONS[current].locked);
    $('rec-banner-note').hidden = current !== 'general';
  }

  /** Red dot: a field error in the section; amber: a hotkey does not work. */
  function refreshMarks() {
    const marks = {};
    for (const field of Object.keys(FieldErrors.get())) {
      marks[FIELD_SECTION[field] || 'record'] = 'error';
    }
    const hk = app.hotkeyStatus;
    if (!marks.hotkeys && (hk.invalid.length || hk.busy.length)) marks.hotkeys = 'warn';
    for (const b of items()) {
      const m = marks[b.dataset.section];
      if (m) b.dataset.mark = m;
      else delete b.dataset.mark;
    }
  }

  /** The first section with an error, for the status button. */
  function showFirstError() {
    const fields = Object.keys(FieldErrors.get());
    if (fields.length) show(FIELD_SECTION[fields[0]] || 'record');
  }

  function init() {
    const list = items();
    list.forEach((b, i) => {
      b.addEventListener('click', () => show(b.dataset.section));
      b.addEventListener('keydown', (e) => {
        const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
        if (!step) return;
        e.preventDefault();
        const next = list[(i + step + list.length) % list.length];
        next.focus();
        show(next.dataset.section);
      });
    });
    show(current);
  }

  return { init, show, relabel, refreshBanner, refreshMarks, showFirstError };
})();
