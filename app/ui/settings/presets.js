// Section «Пресеты»: preset cards, the «Добавить» menu, the preset editor
// dialog and the delete confirmation. Preset changes are saved at once.
'use strict';

const KIND_ICONS = { window: 'window', monitor: 'monitor', region: 'region' };

const Presets = (() => {
  function render() {
    const list = $('presets');
    list.textContent = '';
    const { presets, active_preset: activeId } = app.settings;
    $('presets-empty').hidden = presets.length > 0;
    $('add-btn').hidden = presets.length === 0;
    for (const p of presets) list.append(card(p, p.id === activeId));
    Main.applyLock();
  }

  function card(p, active) {
    const li = el('li', active ? 'preset active' : 'preset');
    const tile = el('span', 'tile');
    tile.append(icon(KIND_ICONS[kindOf(p.target)]));

    const text = el('div', 'preset-text');
    const name = el('div', 'preset-name');
    name.append(el('span', '', p.name));
    if (active) name.append(el('span', 'badge', 'Активный'));
    const desc = el('div', 'preset-desc', describeTarget(p.target));
    desc.title = desc.textContent;
    text.append(name, desc);

    const actions = el('div', 'preset-actions');
    if (!active) {
      const make = button('Сделать активным', null, () => makeActive(p.id));
      actions.append(make);
    }
    actions.append(
      iconButton('Изменить', 'edit', () => Editor.open(kindOf(p.target), p)),
      iconButton('Удалить', 'trash', () => confirmDelete(p)),
    );
    li.append(tile, text, actions);
    return li;
  }

  function button(text, ic, onClick) {
    const b = el('button', 'btn lockable');
    b.type = 'button';
    if (ic) b.append(icon(ic));
    b.append(el('span', '', text));
    b.addEventListener('click', onClick);
    return b;
  }

  function iconButton(label, ic, onClick) {
    const b = el('button', 'btn subtle icon-only lockable');
    b.type = 'button';
    b.title = label;
    b.setAttribute('aria-label', label);
    b.append(icon(ic));
    b.addEventListener('click', onClick);
    return b;
  }

  function changed() {
    render();
    Autosave.now('engine');
  }

  function makeActive(id) {
    app.settings.active_preset = id;
    changed();
  }

  function confirmDelete(p) {
    const dlg = $('confirm');
    $('confirm-text').textContent = `Пресет «${p.name}» будет удалён. Это действие нельзя отменить.`;
    dlg.returnValue = '';
    dlg.onclose = () => {
      if (dlg.returnValue !== 'yes' || app.recording) return;
      const s = app.settings;
      s.presets = s.presets.filter((x) => x.id !== p.id);
      if (s.active_preset === p.id) s.active_preset = s.presets.length ? s.presets[0].id : null;
      changed();
    };
    dlg.showModal();
  }

  // ---- «Добавить» menu ----

  function openMenu() {
    $('add-menu').hidden = false;
    $('add-btn').setAttribute('aria-expanded', 'true');
    $('add-menu').querySelector('.menu-item').focus();
  }

  function closeMenu(refocus) {
    if ($('add-menu').hidden) return;
    $('add-menu').hidden = true;
    $('add-btn').setAttribute('aria-expanded', 'false');
    if (refocus) $('add-btn').focus();
  }

  function init() {
    $('add-btn').addEventListener('click', () => {
      if ($('add-menu').hidden) openMenu();
      else closeMenu(false);
    });
    const items = [...$('add-menu').querySelectorAll('.menu-item')];
    items.forEach((item, i) => {
      item.addEventListener('click', () => {
        closeMenu(false);
        Editor.open(item.dataset.kind);
      });
      item.addEventListener('keydown', (e) => {
        const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
        if (step) {
          e.preventDefault();
          items[(i + step + items.length) % items.length].focus();
        } else if (e.key === 'Escape') {
          closeMenu(true);
        }
      });
    });
    document.addEventListener('mousedown', (e) => {
      if (!$('add-wrap').contains(e.target)) closeMenu(false);
    });
    $('add-wrap').addEventListener('focusout', (e) => {
      if (!$('add-wrap').contains(e.relatedTarget)) closeMenu(false);
    });
    for (const b of document.querySelectorAll('[data-add]')) {
      b.addEventListener('click', () => Editor.open(b.dataset.add));
    }
    Editor.init();
  }

  return { init, render, changed, closeMenu };
})();

// ---------- preset editor ----------

const Editor = (() => {
  const state = {
    kind: null,     // 'window' | 'monitor' | 'region'
    preset: null,   // preset being edited, or null for a new one
    exe: '',
    rect: null,
    autoName: true, // the name follows the selection until typed in
  };

  const TITLES = {
    window: ['Новый пресет — окно', 'Пресет — окно'],
    monitor: ['Новый пресет — монитор', 'Пресет — монитор'],
    region: ['Новый пресет — область', 'Пресет — область'],
  };

  function open(kind, preset) {
    if (app.recording) return;
    state.kind = kind;
    state.preset = preset || null;
    state.exe = '';
    state.rect = null;
    state.autoName = !preset;
    $('ed-title').textContent = TITLES[kind][preset ? 1 : 0];
    $('ed-error').textContent = '';
    setCount('', '');
    $('ed-name').value = preset ? preset.name : '';
    $('ed-windows').hidden = kind !== 'window';
    $('editor').classList.toggle('wide', kind === 'window'); // room for the card grid
    $('ed-window-fields').hidden = kind !== 'window';
    $('ed-monitor-fields').hidden = kind === 'window';
    $('ed-region-fields').hidden = kind !== 'region';

    if (kind === 'window') {
      const w = preset ? preset.target.Window : null;
      state.exe = w ? w.exe_name : '';
      $('ed-exe').value = state.exe;
      $('ed-title-part').value = w ? w.title_contains : '';
      loadWindowList();
      updateCount();
    } else {
      const t = preset ? (preset.target.Monitor || preset.target.Region) : null;
      fillMonitorSelect(t ? t.device_name : null);
      if (kind === 'region') {
        const r = preset ? preset.target.Region : null;
        state.rect = r ? { ...r.rect } : null;
        // The engine refuses a region whose monitor size changed; a rect kept
        // with the new size would slip past that check, so it must be redone.
        const m = selectedMonitor();
        if (r && m && (m.width !== r.monitor_width || m.height !== r.monitor_height)) {
          state.rect = null;
          $('ed-error').textContent = 'Разрешение монитора изменилось — выделите область заново';
        }
        renderRect();
      }
      if (!preset) suggestName();
    }
    $('editor').showModal();
    if (kind !== 'window') $('ed-name').focus();
  }

  function close() {
    if ($('editor').open) $('editor').close();
  }

  function fillMonitorSelect(deviceName) {
    const sel = $('ed-monitor');
    sel.textContent = '';
    app.monitors.forEach((m, i) => {
      const o = el('option', '', monitorLabel(m, i));
      o.value = m.device_name;
      sel.append(o);
    });
    if (deviceName && !app.monitors.some((m) => m.device_name === deviceName)) {
      const o = el('option', '', `${shortDevice(deviceName)} (не подключён)`);
      o.value = deviceName;
      sel.append(o);
    }
    if (deviceName) sel.value = deviceName;
  }

  function selectedMonitor() {
    return app.monitors.find((m) => m.device_name === $('ed-monitor').value) || null;
  }

  function suggestName() {
    if (!state.autoName) return;
    if (state.kind === 'window') return; // set when a window is chosen
    const i = app.monitors.findIndex((m) => m.device_name === $('ed-monitor').value);
    const n = i >= 0 ? ` ${i + 1}` : '';
    $('ed-name').value = state.kind === 'monitor' ? `Монитор${n}` : `Область${n}`;
  }

  // Each load bumps the generation; snapshot results of an older one (a
  // newer «Обновить», or the editor closed) are dropped.
  let listGen = 0;
  const SHOTS_IN_FLIGHT = 3;

  async function loadWindowList() {
    const gen = ++listGen;
    const list = $('ed-window-list');
    list.textContent = '';
    const windows = await invoke('list_windows');
    if (gen !== listGen) return;
    if (!windows.length) list.append(el('li', 'none', 'Нет открытых окон'));
    const cards = windows.map((w) => {
      const li = windowCard(w, list);
      list.append(li);
      return { w, li };
    });
    // At most SHOTS_IN_FLIGHT snapshot requests at a time, in list order.
    let next = 0;
    const worker = async () => {
      while (next < cards.length && gen === listGen) {
        const { w, li } = cards[next++];
        let shot = null;
        try {
          shot = await invoke('window_thumbnail', { id: w.id });
        } catch {
          shot = null; // keep the placeholder; the card stays selectable
        }
        if (gen !== listGen) return;
        showShot(li, shot);
      }
    };
    for (let i = 0; i < SHOTS_IN_FLIGHT; i++) worker();
  }

  function dropWindowList() {
    listGen++;
    $('ed-window-list').textContent = ''; // snapshots live only while shown
  }

  function windowCard(w, list) {
    const li = el('li', 'win-card');
    li.tabIndex = 0;
    li.setAttribute('role', 'option');
    li.title = `${w.exe_name} — ${w.title}`;
    const thumb = el('div', 'thumb');
    thumb.append(icon('window', 'ph'));
    const cap = el('div', 'cap');
    cap.append(icon('window', 'app-ic'), el('span', 'exe', w.exe_name), el('span', 'title', w.title));
    li.append(thumb, cap);
    const selected = Boolean(state.exe) && w.exe_name === state.exe;
    li.classList.toggle('selected', selected);
    li.setAttribute('aria-selected', String(selected));
    const choose = () => {
      list.querySelectorAll('li').forEach((x) => {
        x.classList.remove('selected');
        x.setAttribute('aria-selected', 'false');
      });
      li.classList.add('selected');
      li.setAttribute('aria-selected', 'true');
      state.exe = w.exe_name;
      $('ed-exe').value = w.exe_name;
      $('ed-title-part').value = w.suggested_title;
      if (state.autoName) $('ed-name').value = w.suggested_title || w.exe_name;
      updateCount();
    };
    li.addEventListener('click', choose);
    li.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        choose();
      }
    });
    return li;
  }

  function img(src, cls) {
    const i = el('img', cls);
    i.src = src;
    i.alt = '';
    i.draggable = false;
    return i;
  }

  // Fills a card from a `window_thumbnail` result: the snapshot, else the
  // large icon (with «Свёрнуто» for a minimized window), else the placeholder.
  function showShot(li, shot) {
    if (!shot) return; // the window is gone
    if (shot.icon) li.querySelector('.app-ic').replaceWith(img(shot.icon, 'app-ic'));
    const thumb = li.querySelector('.thumb');
    if (shot.image) {
      thumb.replaceChildren(img(shot.image, 'shot'));
    } else if (shot.icon || shot.minimized) {
      const big = el('div', 'big');
      big.append(shot.icon ? img(shot.icon, 'big-ic') : icon('window', 'ph'));
      if (shot.minimized) big.append(el('span', 'note', 'Свёрнуто'));
      thumb.replaceChildren(big);
    }
  }

  function setCount(text, kind) {
    const c = $('ed-count');
    c.textContent = '';
    c.className = `count ${kind}`;
    if (!text) return;
    c.append(icon(kind === 'good' ? 'check' : 'warn'), el('span', '', text));
  }

  let countTimer = null;
  let countSeq = 0;
  function updateCount() {
    clearTimeout(countTimer);
    if (!state.exe) {
      setCount('', '');
      return;
    }
    countTimer = setTimeout(async () => {
      const seq = ++countSeq;
      const n = await invoke('count_matches', { exe: state.exe, title: $('ed-title-part').value });
      if (seq !== countSeq) return; // a newer request is on its way
      let text = 'Сейчас подходит ровно одно окно';
      if (n === 0) text = 'Сейчас таких окон нет — пресет сработает, когда окно откроется';
      else if (n > 1) text = `Сейчас подходит окон: ${n} — уточните часть заголовка`;
      setCount(text, n === 1 ? 'good' : 'bad');
    }, 200);
  }

  function renderRect() {
    const r = state.rect;
    const span = $('ed-rect');
    span.textContent = r ? `${r.w}×${r.h} от (${r.x}, ${r.y})` : 'Не выбрана';
    span.className = r ? '' : 'none';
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
        state.rect = rect;
        renderRect();
      }
    } catch (e) {
      $('ed-error').textContent = String(e);
    }
  }

  function target() {
    if (state.kind === 'window') {
      if (!state.exe) return 'Выберите окно в списке';
      return { Window: { exe_name: state.exe, title_contains: $('ed-title-part').value.trim() } };
    }
    const m = selectedMonitor();
    if (state.kind === 'monitor') {
      if (!m) return 'Выберите подключённый монитор';
      return { Monitor: { device_name: m.device_name, width: m.width, height: m.height } };
    }
    if (!m) return 'Выберите подключённый монитор';
    if (!state.rect) return 'Выделите область';
    return {
      Region: {
        device_name: m.device_name,
        monitor_width: m.width,
        monitor_height: m.height,
        rect: state.rect,
      },
    };
  }

  function submit(e) {
    e.preventDefault();
    const name = $('ed-name').value.trim();
    if (!name) {
      $('ed-error').textContent = 'Введите название пресета';
      return;
    }
    const t = target();
    if (typeof t === 'string') {
      $('ed-error').textContent = t;
      return;
    }
    if (state.preset) {
      state.preset.name = name;
      state.preset.target = t;
    } else {
      const p = { id: uuid4(), name, target: t };
      app.settings.presets.push(p);
      if (!app.settings.active_preset) app.settings.active_preset = p.id;
    }
    close();
    Presets.changed();
  }

  function init() {
    $('ed-refresh').addEventListener('click', loadWindowList);
    $('ed-title-part').addEventListener('input', updateCount);
    $('ed-name').addEventListener('input', () => { state.autoName = false; });
    $('ed-monitor').addEventListener('change', () => {
      state.rect = null; // a rectangle belongs to its monitor
      if (state.kind === 'region') renderRect();
      suggestName();
    });
    $('ed-pick-region').addEventListener('click', pickRegion);
    $('ed-cancel').addEventListener('click', close);
    $('editor').addEventListener('close', dropWindowList);
    $('editor-form').addEventListener('submit', submit);
  }

  return { init, open, close };
})();
