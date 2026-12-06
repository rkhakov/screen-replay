// Region picker overlay: covers exactly one monitor. Reports the selected
// rectangle in CSS pixels plus devicePixelRatio; the Rust side converts it to
// physical pixels, clamps it to the monitor and rejects anything below 64×64.
// The hint and size label follow the app theme (settings/theme.js).
'use strict';

const { invoke } = window.__TAURI__.core;

const MIN = 64; // physical pixels
const DEFAULT_HINT = 'Выделите область мышью. Enter — подтвердить, Esc — отмена';
const SMALL_HINT = `Слишком маленькая область — нужно не меньше ${MIN}×${MIN}`;
const ERROR_HINT = 'Не удалось передать область — выделите снова или нажмите Esc';

const sel = document.getElementById('sel');
const dim = document.getElementById('dim');
const size = document.getElementById('size');
const hint = document.getElementById('hint');

let start = null;    // drag start point, CSS pixels
let rect = null;     // {x, y, w, h}, CSS pixels, w/h >= 0
let finished = false;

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
    hint.textContent = SMALL_HINT;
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
    hint.textContent = ERROR_HINT;
    return;
  }
  if (!ok) {
    finished = false;
    hint.textContent = SMALL_HINT;
  }
}

window.addEventListener('mousedown', (e) => {
  if (e.button !== 0 || finished) return;
  start = { x: e.clientX, y: e.clientY };
  rect = { x: start.x, y: start.y, w: 0, h: 0 };
  hint.textContent = DEFAULT_HINT;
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
    if (rect.w > 4 || rect.h > 4) hint.textContent = SMALL_HINT;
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

// Theme of the settings window; the overlay works without it.
invoke('get_settings')
  .then((s) => PageTheme.set(s.theme))
  .catch(() => {});

draw();
