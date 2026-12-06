// Recording indicator pill. Rust emits `indicator://show` with
// {kind: "recording" | "finishing" | "saved" | "hidden", secs?} and shows
// or hides the window; this page only draws it. After 2 s of «Сохранено» it
// asks Rust to hide. "hidden" stops the clock and clears the pill.
'use strict';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const SAVED_MS = 2000;
const TICK_MS = 250;

const pill = document.getElementById('pill');
const text = document.getElementById('text');

let tick = null;      // interval of the running clock
let hideTimer = null; // pending hide after «Сохранено»

const pad = (n) => String(n).padStart(2, '0');

function stopTimers() {
  clearInterval(tick);
  clearTimeout(hideTimer);
  tick = null;
  hideTimer = null;
}

// Redraws every TICK_MS with whole seconds elapsed since the event.
function run(draw) {
  const t0 = performance.now();
  const frame = () => draw(Math.floor((performance.now() - t0) / 1000));
  frame();
  tick = setInterval(frame, TICK_MS);
}

function show({ kind, secs }) {
  stopTimers();
  if (kind === 'hidden') {
    text.textContent = '';
    pill.hidden = true;
    return;
  }
  pill.hidden = false;
  pill.dataset.kind = kind;
  if (kind === 'recording') {
    run((s) => {
      text.textContent = `REC ${pad(Math.floor(s / 60))}:${pad(s % 60)}`;
    });
  } else if (kind === 'finishing') {
    run((s) => {
      const left = Math.max(0, (secs || 0) - s);
      text.textContent = `Дописываю… ${Math.floor(left / 60)}:${pad(left % 60)}`;
    });
  } else {
    text.textContent = 'Сохранено';
    hideTimer = setTimeout(() => {
      hideTimer = null;
      invoke('indicator_hide').catch(() => {});
    }, SAVED_MS);
  }
}

listen('indicator://show', (e) => show(e.payload));
