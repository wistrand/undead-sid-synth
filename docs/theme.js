// Dark or light: the system's choice, or the other one picked with the button this adds to the
// menu, kept in this browser. Loaded in the head, before the page is drawn, so it never flashes.
// style.css and lab.css give the light colors to :root[data-theme="light"]; a page without
// scripts stays dark. A page that draws with the colors listens for 'themechange' on document.
(() => {
  const KEY = 'undead-sid.theme';
  const system = matchMedia('(prefers-color-scheme: light)');
  const root = document.documentElement;
  const read = () => { try { return localStorage.getItem(KEY); } catch (err) { return null; } };
  let picked = read(), button = null;
  const systems = () => system.matches ? 'light' : 'dark';
  function apply() {
    const theme = picked === 'light' || picked === 'dark' ? picked : systems();
    if (root.dataset.theme === theme) return;
    root.dataset.theme = theme;
    // The browser's own bar.
    for (const meta of document.querySelectorAll('meta[name="theme-color"]')) meta.remove();
    document.head.append(Object.assign(document.createElement('meta'), { name: 'theme-color', content: theme === 'light' ? '#f6f5fb' : '#0e0d1a' }));
    show();
    document.dispatchEvent(new Event('themechange'));
  }
  // A moon while dark, a sun while light.
  const MOON = '<path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z" fill="currentColor"/>';
  const SUN = '<circle cx="12" cy="12" r="4.2" fill="currentColor"/><path d="M12 2.5v2.5M12 19v2.5M2.5 12H5M19 12h2.5M5.3 5.3l1.8 1.8M16.9 16.9l1.8 1.8M5.3 18.7l1.8-1.8M16.9 7.1l1.8-1.8" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>';
  function show() {
    if (!button) return;
    const light = root.dataset.theme === 'light';
    button.innerHTML = '<svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">' + (light ? SUN : MOON) + '</svg>';
    button.setAttribute('aria-label', light ? 'Use dark colors' : 'Use light colors');
    button.title = light ? 'Light colors. Click for dark.' : 'Dark colors. Click for light.';
  }
  apply();
  system.addEventListener('change', apply);
  // Another tab of these pages picked.
  addEventListener('storage', (event) => { if (event.key === KEY) { picked = read(); apply(); } });
  addEventListener('DOMContentLoaded', () => {
    const links = document.querySelector('nav .links');
    if (!links) return;
    button = Object.assign(document.createElement('button'), { type: 'button', className: 'theme' });
    button.addEventListener('click', () => {
      const next = root.dataset.theme === 'light' ? 'dark' : 'light';
      // The system's own choice is followed again, also when it changes later.
      picked = next === systems() ? null : next;
      try { if (picked) localStorage.setItem(KEY, picked); else localStorage.removeItem(KEY); } catch (err) { /* for this page only */ }
      apply();
    });
    links.append(button);
    show();
  });
})();
