// Region picker overlay: covers exactly one monitor. Reports the selected
// rectangle in CSS pixels plus devicePixelRatio; the Rust side converts it to
// physical pixels, clamps it to the monitor and rejects anything below 64×64.
// The hint and size label follow the app theme (settings/theme.js) and
// language (i18n.js).
'use strict';

const { invoke } = window.__TAURI__.core;

const MIN = 64; // physical pixels
const DEFAULT_HINT = 'ui.region.hint';
const SMALL_HINT = 'ui.region.small';
const ERROR_HINT = 'ui.region.error';

const sel = document.getElementById('sel');
const dim = document.getElementById('dim');
const size = document.getElementById('size');
const hint = document.getElementById('hint');

let start = null;    // drag start point, CSS pixels
let rect = null;     // {x, y, w, h}, CSS pixels, w/h >= 0
let finished = false;
let hintKey = DEFAULT_HINT;

function showHint(key) {
  hintKey = key;
  hint.textContent = t(key, { min: MIN });
}

function physical(v) {
  return Math.round(v * window.devicePixelRatio);
}

function draw() {
  if (!rect) {
    sel.hidden = true;
    dim.hidden = false;
    return;
  }
  dim.hidden = true; // the selection's shadow dims the rest
  sel.hidden = false;
  sel.style.left = `${rect.x}px`;
  sel.style.top = `${rect.y}px`;
  sel.style.width = `${rect.w}px`;
  sel.style.height = `${rect.h}px`;
  size.textContent = `${physical(rect.w)} × ${physical(rect.h)}`;
}

function tooSmall(r) {
  return physical(r.w) < MIN || physical(r.h) < MIN;
}

async function finish(r) {
  if (finished) return;
  if (r && tooSmall(r)) {
    showHint(SMALL_HINT);
    return;
  }
  finished = true;
  let ok = false;
  try {
    ok = await invoke('region_done', { rect: r, dpr: window.devicePixelRatio });
  } catch (err) {
    // Stay usable: the user can select again or cancel with Esc.
    console.error('region_done failed', err);
    finished = false;
    showHint(ERROR_HINT);
    return;
  }
  if (!ok) {
    finished = false;
    showHint(SMALL_HINT);
  }
}

window.addEventListener('mousedown', (e) => {
  if (e.button !== 0 || finished) return;
  start = { x: e.clientX, y: e.clientY };
  rect = { x: start.x, y: start.y, w: 0, h: 0 };
  showHint(DEFAULT_HINT);
  draw();
});

window.addEventListener('mousemove', (e) => {
  if (!start) return;
  const x = Math.max(0, Math.min(e.clientX, window.innerWidth));
  const y = Math.max(0, Math.min(e.clientY, window.innerHeight));
  rect = {
    x: Math.min(start.x, x),
    y: Math.min(start.y, y),
    w: Math.abs(x - start.x),
    h: Math.abs(y - start.y),
  };
  draw();
});

window.addEventListener('mouseup', (e) => {
  if (e.button !== 0 || !start) return;
  start = null;
  if (rect && tooSmall(rect)) {
    // A click or a tiny drag: start over.
    if (rect.w > 4 || rect.h > 4) showHint(SMALL_HINT);
    rect = null;
    draw();
    return;
  }
  finish(rect);
});

window.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    e.preventDefault();
    finish(null);
  } else if (e.key === 'Enter' && rect) {
    e.preventDefault();
    finish(rect);
  }
});

window.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  finish(null);
});

// Theme and texts of the settings window; the overlay works without them.
invoke('get_settings')
  .then((s) => PageTheme.set(s.theme))
  .catch(() => {});
loadStrings()
  .then(() => {
    applyStatic(document);
    showHint(hintKey);
  })
  .catch((e) => console.error('get_strings failed', e));
onLanguageChanged(() => showHint(hintKey));

draw();
