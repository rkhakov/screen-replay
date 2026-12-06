// Settings window: shared state and helpers. The window talks to the Rust
// side through window.__TAURI__ (app.withGlobalTauri); see
// app/src-tauri/src/commands.rs. Scripts are plain (no bundler) and share
// the page's global scope; load order is in index.html.
'use strict';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);

/** Shared state of the window. */
const app = {
  settings: null,   // working copy; always holds valid values only
  saved: null,      // what the Rust side last accepted
  monitors: [],     // from list_monitors
  hotkeyStatus: { invalid: [], busy: [] },
  recording: false,
};

const LOCKED_TITLE = 'Недоступно во время записи';

function clone(v) {
  return JSON.parse(JSON.stringify(v));
}

/** `<svg class="ic"><use href="#i-name"/></svg>` */
function icon(name, cls) {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('class', cls ? `ic ${cls}` : 'ic');
  svg.setAttribute('aria-hidden', 'true');
  const use = document.createElementNS(ns, 'use');
  use.setAttribute('href', `#i-${name}`);
  svg.append(use);
  return svg;
}

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

function uuid4() {
  const b = crypto.getRandomValues(new Uint8Array(16));
  b[6] = (b[6] & 0x0f) | 0x40;
  b[8] = (b[8] & 0x3f) | 0x80;
  const h = Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}

// "\\.\DISPLAY1" -> "DISPLAY1"
function shortDevice(name) {
  return name.replace(/^\\\\\.\\/, '');
}

function monitorLabel(m, i) {
  return `Монитор ${i + 1} — ${shortDevice(m.device_name)} ${m.width}×${m.height}`;
}

function kindOf(target) {
  return target.Window ? 'window' : target.Monitor ? 'monitor' : 'region';
}

function describeTarget(t) {
  if (t.Window) {
    const title = t.Window.title_contains ? ` · «${t.Window.title_contains}»` : '';
    return `Окно ${t.Window.exe_name}${title}`;
  }
  if (t.Monitor) {
    const i = app.monitors.findIndex((m) => m.device_name === t.Monitor.device_name);
    const n = i >= 0 ? `Монитор ${i + 1}` : 'Монитор';
    return `${n} · ${shortDevice(t.Monitor.device_name)} ${t.Monitor.width}×${t.Monitor.height}`;
  }
  if (t.Region) {
    const r = t.Region.rect;
    return `Область ${r.w}×${r.h} от (${r.x}, ${r.y}) · ${shortDevice(t.Region.device_name)}`;
  }
  return '';
}

function sameKeys(a, b) {
  return a.trim().toLowerCase() === b.trim().toLowerCase();
}

/** Non-negative integer typed in an input, or null. */
function intValue(input) {
  const v = input.value.trim();
  return /^\d{1,6}$/.test(v) ? Number(v) : null;
}
