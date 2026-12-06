// Recording indicator pill. Rust emits `indicator://show` with
// {kind: "recording" | "finishing" | "saved" | "preview" | "hidden", ms?}
// and shows or hides the window; this page only draws it. `ms` is the time
// recorded so far ("recording") or left ("finishing"); the clock goes on
// from it. After 2 s of "saved" or the preview it asks Rust to hide.
// "hidden" stops the clock and clears the pill. Texts come from i18n.js; a
// shown pill redraws in a new language.
'use strict';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const TRANSIENT_MS = 2000; // "saved" and the preview
const TICK_MS = 250;

const pill = document.getElementById('pill');
const text = document.getElementById('text');

let tick = null;      // interval of the running clock
let hideTimer = null; // pending hide after "saved"
let redraw = null;    // draws the current text again (language change)

const pad = (n) => String(n).padStart(2, '0');

function stopTimers() {
  clearInterval(tick);
  clearTimeout(hideTimer);
  tick = null;
  hideTimer = null;
  redraw = null;
}

// Redraws every TICK_MS with the milliseconds elapsed since the event.
function run(draw) {
  const t0 = performance.now();
  const frame = () => draw(performance.now() - t0);
  frame();
  tick = setInterval(frame, TICK_MS);
  redraw = frame;
}

function show({ kind, ms }) {
  stopTimers();
  if (kind === 'hidden') {
    text.textContent = '';
    pill.hidden = true;
    return;
  }
  pill.hidden = false;
  pill.dataset.kind = kind;
  const base = ms || 0;
  if (kind === 'recording') {
    run((dt) => {
      const s = Math.floor((base + dt) / 1000);
      text.textContent = `REC ${pad(Math.floor(s / 60))}:${pad(s % 60)}`;
    });
  } else if (kind === 'finishing') {
    run((dt) => {
      const left = Math.max(0, Math.ceil((base - dt) / 1000));
      text.textContent = t('ui.pill.finishing', { time: `${Math.floor(left / 60)}:${pad(left % 60)}` });
    });
  } else {
    const key = kind === 'preview' ? 'ui.pill.preview' : 'ui.pill.saved';
    redraw = () => { text.textContent = t(key); };
    redraw();
    hideTimer = setTimeout(() => {
      hideTimer = null;
      invoke('indicator_hide').catch(() => {});
    }, TRANSIENT_MS);
  }
}

listen('indicator://show', (e) => show(e.payload));
loadStrings()
  .then(() => {
    applyStatic(document);
    if (redraw) redraw();
  })
  .catch((e) => console.error('get_strings failed', e));
onLanguageChanged(() => {
  if (redraw) redraw();
});
