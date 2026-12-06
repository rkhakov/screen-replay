// Settings window: shared state and helpers. The window talks to the Rust
// side through window.__TAURI__ (app.withGlobalTauri); see
// app/src-tauri/src/commands.rs. Scripts are plain (no bundler) and share
// the page's global scope; load order is in index.html. Texts come from
// i18n.js: t(key, args).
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

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

// A device name of a monitor that is not connected, shortened:
// "\\.\DISPLAY1" -> "DISPLAY1"; a display UUID (macOS) -> its first 8 characters.
function shortDevice(name) {
  if (UUID_RE.test(name)) return name.slice(0, 8);
  return name.replace(/^\\\\\.\\/, '');
}

// What to show for a device name: the connected monitor's label, else the short name.
function deviceLabel(name) {
  const m = app.monitors.find((mon) => mon.device_name === name);
  return m ? m.label : shortDevice(name);
}

function monitorLabel(m, i) {
  return `${t('ui.monitor_n', { n: i + 1 })} — ${m.label} ${m.width}×${m.height}`;
}

/** "1280×720 at (0, 0)" */
function rectLabel(r) {
  return t('ui.rect', { w: r.w, h: r.h, x: r.x, y: r.y });
}

function kindOf(target) {
  return target.Window ? 'window' : target.Monitor ? 'monitor' : 'region';
}

function describeTarget(target) {
  const { Window: w, Monitor: mon, Region: reg } = target;
  if (w) {
    return w.title_contains
      ? t('ui.target.window_title', { exe: w.exe_name, title: w.title_contains })
      : t('ui.target.window', { exe: w.exe_name });
  }
  if (mon) {
    const i = app.monitors.findIndex((m) => m.device_name === mon.device_name);
    const n = i >= 0 ? t('ui.monitor_n', { n: i + 1 }) : t('ui.kind.monitor');
    return `${n} · ${deviceLabel(mon.device_name)} ${mon.width}×${mon.height}`;
  }
  if (reg) {
    return `${t('ui.target.region', { rect: rectLabel(reg.rect) })} · ${deviceLabel(reg.device_name)}`;
  }
  return '';
}

// Modifier spellings the hotkey plugin treats as the same key.
const MOD_ALIASES = { cmd: 'super', command: 'super', option: 'alt', control: 'ctrl' };

function normKeys(k) {
  return k.trim().toLowerCase().split('+').map((p) => MOD_ALIASES[p] || p).join('+');
}

function sameKeys(a, b) {
  return normKeys(a) === normKeys(b);
}

/** Non-negative integer typed in an input, or null. */
function intValue(input) {
  const v = input.value.trim();
  return /^\d{1,6}$/.test(v) ? Number(v) : null;
}
