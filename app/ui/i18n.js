// UI texts shared by every page (settings, region picker, pill). The texts
// come from locales/*.json through the `get_strings` command; the language
// is the app's, not the page's. Plain script: it defines the globals
// loadStrings, t, applyStatic and onLanguageChanged.
'use strict';

const I18n = (() => {
  let strings = {};
  const warned = new Set();

  /** Fetches the texts of the current language; sets <html lang>. */
  async function load() {
    const p = await window.__TAURI__.core.invoke('get_strings');
    strings = p.strings || {};
    document.documentElement.lang = p.lang;
  }

  /**
   * The text of `key` with each `{name}` replaced by `args[name]`, in one
   * pass (inserted values are not scanned again; unknown names stay as
   * they are). A missing key shows as the key itself.
   */
  function t(key, args) {
    let text = strings[key];
    if (text === undefined) {
      if (!warned.has(key)) {
        warned.add(key);
        console.warn(`missing text: ${key}`);
      }
      text = key;
    }
    if (!args) return text;
    return text.replace(/\{([^{}]*)\}/g, (m, name) =>
      (Object.prototype.hasOwnProperty.call(args, name) ? String(args[name]) : m));
  }

  const ATTRS = [
    ['data-i18n-title', 'title'],
    ['data-i18n-aria', 'aria-label'],
    ['data-i18n-placeholder', 'placeholder'],
  ];

  /** Fills the static texts under `root` from their data-i18n* keys. */
  function applyStatic(root) {
    for (const e of root.querySelectorAll('[data-i18n]')) e.textContent = t(e.dataset.i18n);
    for (const [data, attr] of ATTRS) {
      for (const e of root.querySelectorAll(`[${data}]`)) e.setAttribute(attr, t(e.getAttribute(data)));
    }
  }

  /** Runs `redraw` after the texts of a new language are loaded and applied. */
  function onChange(redraw) {
    window.__TAURI__.event.listen('language-changed', async () => {
      try {
        await load();
      } catch (e) {
        console.error('get_strings failed', e);
        return;
      }
      applyStatic(document);
      redraw();
    });
  }

  return { load, t, applyStatic, onChange };
})();

const loadStrings = I18n.load;
const t = I18n.t;
const applyStatic = I18n.applyStatic;
const onLanguageChanged = I18n.onChange;
