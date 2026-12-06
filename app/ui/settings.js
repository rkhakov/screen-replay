// Settings window. Talks to the Rust side through window.__TAURI__
// (app.withGlobalTauri); see app/src-tauri/src/commands.rs.
'use strict';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);

const HOTKEY_FIELDS = { 'hk-start': 'start', 'hk-stop': 'stop', 'hk-next': 'next_preset' };
const MODIFIER_CODES = new Set([
  'ControlLeft', 'ControlRight', 'ShiftLeft', 'ShiftRight',
  'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight', 'OSLeft', 'OSRight',
]);

let settings = null;       // working copy, sent on «Сохранить»
let monitors = [];         // from list_monitors
let hotkeyStatus = { invalid: [], busy: [] };
let recording = false;

// ---------- helpers ----------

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

function describeTarget(t) {
  if (t.Window) {
    const title = t.Window.title_contains ? ` / «${t.Window.title_contains}»` : '';
    return `окно: ${t.Window.exe_name}${title}`;
  }
  if (t.Monitor) {
    return `монитор: ${shortDevice(t.Monitor.device_name)} ${t.Monitor.width}×${t.Monitor.height}`;
  }
  if (t.Region) {
    const r = t.Region.rect;
    return `область: ${shortDevice(t.Region.device_name)} ${r.w}×${r.h} от (${r.x}, ${r.y})`;
  }
  return '';
}

function sameKeys(a, b) {
  return a.trim().toLowerCase() === b.trim().toLowerCase();
}

// Non-negative integer from an input, or null.
function intValue(input) {
  const v = input.value.trim();
  return /^\d+$/.test(v) ? Number(v) : null;
}

function setStatus(text, kind) {
  const el = $('status');
  el.textContent = text;
  el.className = `status ${kind || ''}`;
}

function clearErrors() {
  document.querySelectorAll('.err[data-field]').forEach((el) => { el.textContent = ''; });
}

function showFieldError(field, message) {
  const el = document.querySelector(`.err[data-field="${field}"]`);
  if (el) el.textContent = el.textContent ? `${el.textContent} ${message}` : message;
  else setStatus(message, 'bad');
}

// ---------- loading / rendering ----------

async function loadAll() {
  const [s, status, rec, mons] = await Promise.all([
    invoke('get_settings'),
    invoke('get_hotkey_status'),
    invoke('get_state'),
    invoke('list_monitors'),
  ]);
  settings = s;
  hotkeyStatus = status;
  monitors = mons;
  clearErrors();
  setStatus('');
  renderForm();
  renderPresets();
  setRecording(rec);
  updateMemory();
}

function renderForm() {
  $('pre').value = settings.pre_roll_secs;
  $('post').value = settings.post_roll_secs;
  $('fps').value = settings.fps;
  $('cursor').checked = settings.capture_cursor;
  $('dir').textContent = settings.output_dir;
  $('dir').title = settings.output_dir;
  $('autostart').checked = settings.autostart;
  for (const [id, key] of Object.entries(HOTKEY_FIELDS)) {
    $(id).value = settings.hotkeys[key];
  }
  renderHotkeyWarnings();
}

function renderHotkeyWarnings() {
  for (const id of Object.keys(HOTKEY_FIELDS)) {
    const value = $(id).value;
    const warn = document.querySelector(`.hk-warn[data-for="${id}"]`);
    let text = '';
    if (hotkeyStatus.invalid.some((k) => sameKeys(k, value))) text = '⚠ Неверное сочетание';
    else if (hotkeyStatus.busy.some((k) => sameKeys(k, value))) text = '⚠ Занято другой программой';
    warn.textContent = text;
  }
}

function renderPresets() {
  const list = $('presets');
  list.textContent = '';
  $('presets-empty').hidden = settings.presets.length > 0;
  for (const p of settings.presets) {
    const li = document.createElement('li');

    const label = document.createElement('label');
    label.className = 'preset-name';
    const radio = document.createElement('input');
    radio.type = 'radio';
    radio.name = 'active';
    radio.className = 'lockable';
    radio.checked = settings.active_preset === p.id;
    radio.addEventListener('change', () => { settings.active_preset = p.id; });
    label.append(radio, ` ${p.name}`);

    const desc = document.createElement('span');
    desc.className = 'muted target';
    desc.textContent = describeTarget(p.target);

    const edit = document.createElement('button');
    edit.textContent = 'Изм';
    edit.className = 'lockable';
    edit.addEventListener('click', () => openEditor(kindOf(p.target), p));

    const del = document.createElement('button');
    del.textContent = 'Удал';
    del.className = 'lockable';
    del.addEventListener('click', () => {
      settings.presets = settings.presets.filter((x) => x.id !== p.id);
      if (settings.active_preset === p.id) {
        settings.active_preset = settings.presets.length ? settings.presets[0].id : null;
      }
      renderPresets();
      setStatus('Не сохранено', 'muted');
    });

    li.append(label, desc, edit, del);
    list.append(li);
  }
  setRecording(recording);
}

function kindOf(target) {
  return target.Window ? 'window' : target.Monitor ? 'monitor' : 'region';
}

function setRecording(rec) {
  recording = rec;
  $('rec-banner').hidden = !rec;
  $('save').disabled = rec;
  document.querySelectorAll('.lockable').forEach((el) => { el.disabled = rec; });
  if (rec && $('editor').open) closeEditor();
}

// ---------- memory estimate ----------

let memoryTimer = null;
function updateMemory() {
  clearTimeout(memoryTimer);
  memoryTimer = setTimeout(async () => {
    const fps = intValue($('fps'));
    const pre = intValue($('pre'));
    if (fps === null || pre === null || fps < 1 || fps > 60 || pre > 300) {
      $('mem').textContent = '';
      return;
    }
    const bytes = await invoke('memory_estimate', { fps, preSecs: pre });
    $('mem').textContent = `(~${Math.round(bytes / (1024 * 1024))} МБ памяти)`;
  }, 150);
}

// ---------- hotkey capture ----------

// KeyboardEvent.code -> key name of the global-shortcut plugin.
function keyName(code) {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit\d$/.test(code)) return code.slice(5);
  return code; // F9, Space, ArrowUp, Numpad1, Minus, ... are accepted as is
}

function setupHotkeyField(input) {
  let previous = '';
  input.addEventListener('focus', () => {
    previous = input.value;
    input.value = '';
    input.placeholder = 'Нажмите сочетание…';
  });
  input.addEventListener('blur', () => {
    if (!input.value) input.value = previous;
    input.placeholder = '';
  });
  input.addEventListener('keydown', (e) => {
    if (e.code === 'Tab' && !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey) return;
    e.preventDefault();
    if (e.code === 'Escape') {
      input.value = '';
      input.blur();
      return;
    }
    if (MODIFIER_CODES.has(e.code)) return;
    const mods = [];
    if (e.ctrlKey) mods.push('Ctrl');
    if (e.altKey) mods.push('Alt');
    if (e.shiftKey) mods.push('Shift');
    if (e.metaKey) mods.push('Super');
    if (!mods.length) return; // a modifier is required
    input.value = [...mods, keyName(e.code)].join('+');
    document.querySelector(`.hk-warn[data-for="${input.id}"]`).textContent = '';
    input.blur();
  });
}

// ---------- saving ----------

function collect() {
  clearErrors();
  const pre = intValue($('pre'));
  const post = intValue($('post'));
  const fps = intValue($('fps'));
  let ok = true;
  if (pre === null) { showFieldError('pre_roll', 'Введите целое число секунд'); ok = false; }
  if (post === null) { showFieldError('post_roll', 'Введите целое число секунд'); ok = false; }
  if (fps === null) { showFieldError('fps', 'Введите целое число'); ok = false; }
  if (!ok) return null;
  const hotkeys = {};
  for (const [id, key] of Object.entries(HOTKEY_FIELDS)) hotkeys[key] = $(id).value;
  return {
    ...settings,
    pre_roll_secs: pre,
    post_roll_secs: post,
    fps,
    capture_cursor: $('cursor').checked,
    autostart: $('autostart').checked,
    hotkeys,
  };
}

async function save() {
  const s = collect();
  if (!s) return;
  setStatus('Сохранение…', 'muted');
  try {
    hotkeyStatus = await invoke('save_settings', { s });
    settings = await invoke('get_settings');
    renderForm();
    renderPresets();
    const failed = hotkeyStatus.invalid.length + hotkeyStatus.busy.length;
    setStatus(failed ? 'Сохранено, но не все хоткеи работают' : 'Сохранено', failed ? 'bad' : 'good');
  } catch (e) {
    if (e && Array.isArray(e.fields)) {
      for (const f of e.fields) showFieldError(f.field, f.message);
      setStatus(e.message || 'Исправьте ошибки', 'bad');
    } else {
      setStatus(String(e), 'bad');
    }
  }
}

// ---------- preset editor ----------

const editor = {
  kind: null,     // 'window' | 'monitor' | 'region'
  preset: null,   // preset being edited, or null for a new one
  exe: '',
  rect: null,
  autoName: true, // the name follows the selection until typed in
};

const KIND_TITLES = {
  window: ['Новый пресет — окно', 'Пресет — окно'],
  monitor: ['Новый пресет — монитор', 'Пресет — монитор'],
  region: ['Новый пресет — область', 'Пресет — область'],
};

function openEditor(kind, preset) {
  editor.kind = kind;
  editor.preset = preset || null;
  editor.exe = '';
  editor.rect = null;
  editor.autoName = !preset;
  $('ed-title').textContent = KIND_TITLES[kind][preset ? 1 : 0];
  $('ed-error').textContent = '';
  $('ed-count').textContent = '';
  $('ed-name').value = preset ? preset.name : '';
  $('ed-windows').hidden = kind !== 'window';
  $('ed-window-fields').hidden = kind !== 'window';
  $('ed-monitor-fields').hidden = kind === 'window';
  $('ed-region-fields').hidden = kind !== 'region';

  if (kind === 'window') {
    const w = preset ? preset.target.Window : null;
    editor.exe = w ? w.exe_name : '';
    $('ed-exe').value = editor.exe;
    $('ed-title-part').value = w ? w.title_contains : '';
    loadWindowList();
    updateCount();
  } else {
    const t = preset ? (preset.target.Monitor || preset.target.Region) : null;
    fillMonitorSelect(t ? t.device_name : null);
    if (kind === 'region') {
      const r = preset ? preset.target.Region : null;
      editor.rect = r ? { ...r.rect } : null;
      // The engine refuses a region whose monitor size changed; a rect kept
      // with the new size would slip past that check, so it must be redone.
      const m = selectedMonitor();
      if (r && m && (m.width !== r.monitor_width || m.height !== r.monitor_height)) {
        editor.rect = null;
        $('ed-error').textContent = 'Разрешение монитора изменилось — выделите область заново';
      }
      renderRect();
    }
    if (!preset) suggestName();
  }
  $('editor').showModal();
}

function closeEditor() {
  if ($('editor').open) $('editor').close();
}

function fillMonitorSelect(deviceName) {
  const sel = $('ed-monitor');
  sel.textContent = '';
  monitors.forEach((m, i) => {
    const o = document.createElement('option');
    o.value = m.device_name;
    o.textContent = monitorLabel(m, i);
    sel.append(o);
  });
  if (deviceName && !monitors.some((m) => m.device_name === deviceName)) {
    const o = document.createElement('option');
    o.value = deviceName;
    o.textContent = `${shortDevice(deviceName)} (не подключён)`;
    sel.append(o);
  }
  if (deviceName) sel.value = deviceName;
}

function selectedMonitor() {
  return monitors.find((m) => m.device_name === $('ed-monitor').value) || null;
}

function suggestName() {
  if (!editor.autoName) return;
  if (editor.kind === 'window') return; // set when a window is chosen
  const i = monitors.findIndex((m) => m.device_name === $('ed-monitor').value);
  const n = i >= 0 ? ` ${i + 1}` : '';
  $('ed-name').value = editor.kind === 'monitor' ? `Монитор${n}` : `Область${n}`;
}

async function loadWindowList() {
  const list = $('ed-window-list');
  list.textContent = '';
  const windows = await invoke('list_windows');
  if (!windows.length) {
    const li = document.createElement('li');
    li.className = 'muted';
    li.textContent = 'Нет открытых окон';
    list.append(li);
  }
  for (const w of windows) {
    const li = document.createElement('li');
    const exe = document.createElement('span');
    exe.className = 'exe';
    exe.textContent = w.exe_name;
    const title = document.createElement('span');
    title.className = 'title';
    title.textContent = w.title;
    li.append(exe, title);
    li.title = `${w.exe_name} — ${w.title}`;
    li.addEventListener('click', () => {
      list.querySelectorAll('li').forEach((x) => x.classList.remove('selected'));
      li.classList.add('selected');
      editor.exe = w.exe_name;
      $('ed-exe').value = w.exe_name;
      $('ed-title-part').value = w.suggested_title;
      if (editor.autoName) $('ed-name').value = w.suggested_title || w.exe_name;
      updateCount();
    });
    list.append(li);
  }
}

let countTimer = null;
let countSeq = 0;
function updateCount() {
  clearTimeout(countTimer);
  if (!editor.exe) {
    $('ed-count').textContent = '';
    return;
  }
  countTimer = setTimeout(async () => {
    const seq = ++countSeq;
    const n = await invoke('count_matches', { exe: editor.exe, title: $('ed-title-part').value });
    if (seq !== countSeq) return; // a newer request is on its way
    const el = $('ed-count');
    el.textContent = `Сейчас подходит окон: ${n}`;
    el.className = n === 1 ? 'good' : 'bad';
  }, 200);
}

function renderRect() {
  const r = editor.rect;
  $('ed-rect').textContent = r ? `${r.w}×${r.h} от (${r.x}, ${r.y})` : 'не выбрана';
}

async function pickRegion() {
  const m = selectedMonitor();
  if (!m) {
    $('ed-error').textContent = 'Монитор не подключён';
    return;
  }
  $('ed-error').textContent = '';
  try {
    const rect = await invoke('pick_region', { deviceName: m.device_name });
    if (rect) {
      editor.rect = rect;
      renderRect();
    }
  } catch (e) {
    $('ed-error').textContent = String(e);
  }
}

function editorTarget() {
  if (editor.kind === 'window') {
    if (!editor.exe) return 'Выберите окно';
    return { Window: { exe_name: editor.exe, title_contains: $('ed-title-part').value.trim() } };
  }
  const m = selectedMonitor();
  if (editor.kind === 'monitor') {
    if (!m) return 'Выберите подключённый монитор';
    return { Monitor: { device_name: m.device_name, width: m.width, height: m.height } };
  }
  if (!m) return 'Выберите подключённый монитор';
  if (!editor.rect) return 'Выделите область';
  return {
    Region: {
      device_name: m.device_name,
      monitor_width: m.width,
      monitor_height: m.height,
      rect: editor.rect,
    },
  };
}

function submitEditor(e) {
  e.preventDefault();
  const name = $('ed-name').value.trim();
  if (!name) {
    $('ed-error').textContent = 'Введите название пресета';
    return;
  }
  const target = editorTarget();
  if (typeof target === 'string') {
    $('ed-error').textContent = target;
    return;
  }
  if (editor.preset) {
    editor.preset.name = name;
    editor.preset.target = target;
  } else {
    const p = { id: uuid4(), name, target };
    settings.presets.push(p);
    if (!settings.active_preset) settings.active_preset = p.id;
  }
  closeEditor();
  renderPresets();
  setStatus('Не сохранено', 'muted');
}

// ---------- wiring ----------

function init() {
  $('save').addEventListener('click', save);
  $('pick-dir').addEventListener('click', async () => {
    const dir = await invoke('pick_folder');
    if (dir) {
      settings.output_dir = dir;
      $('dir').textContent = dir;
      $('dir').title = dir;
      setStatus('Не сохранено', 'muted');
    }
  });
  for (const id of ['pre', 'fps']) $(id).addEventListener('input', updateMemory);
  for (const id of Object.keys(HOTKEY_FIELDS)) setupHotkeyField($(id));

  $('add-window').addEventListener('click', () => openEditor('window'));
  $('add-monitor').addEventListener('click', () => openEditor('monitor'));
  $('add-region').addEventListener('click', () => openEditor('region'));
  $('ed-refresh').addEventListener('click', loadWindowList);
  $('ed-title-part').addEventListener('input', updateCount);
  $('ed-name').addEventListener('input', () => { editor.autoName = false; });
  $('ed-monitor').addEventListener('change', () => {
    editor.rect = null; // a rectangle belongs to its monitor
    if (editor.kind === 'region') renderRect();
    suggestName();
  });
  $('ed-pick-region').addEventListener('click', pickRegion);
  $('ed-cancel').addEventListener('click', closeEditor);
  $('editor-form').addEventListener('submit', submitEditor);

  listen('rec-state', (e) => setRecording(Boolean(e.payload)));
  listen('active-preset', (e) => {
    const id = e.payload;
    if (settings && (id === null || settings.presets.some((p) => p.id === id))) {
      settings.active_preset = id;
      renderPresets();
    }
  });
  listen('settings-shown', () => {
    closeEditor();
    loadAll().catch((err) => setStatus(String(err), 'bad'));
  });

  loadAll().catch((err) => setStatus(String(err), 'bad'));
}

init();
