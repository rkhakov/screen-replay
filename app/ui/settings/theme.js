// Colour theme of a page: sets data-theme="light|dark" on <html>.
// "system" follows Windows live through prefers-color-scheme. Loaded in
// <head> so the first paint already has a theme; shared with region.html.
'use strict';

const PageTheme = (() => {
  const dark = window.matchMedia('(prefers-color-scheme: dark)');
  let pref = 'system';

  function apply() {
    const t = pref === 'system' ? (dark.matches ? 'dark' : 'light') : pref;
    document.documentElement.dataset.theme = t;
  }

  dark.addEventListener('change', () => {
    if (pref === 'system') apply();
  });
  apply();

  return {
    /** @param {'system'|'light'|'dark'} p */
    set(p) {
      pref = p === 'light' || p === 'dark' ? p : 'system';
      apply();
    },
  };
})();
