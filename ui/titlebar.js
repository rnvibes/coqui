// On macOS the window has no title bar of its own: the page runs to the top edge and the window's buttons sit over the top
// of the sidebar (`titleBarStyle: "Overlay"` in tauri.conf.json). The page leaves room for them, except in full screen,
// where macOS hides them; the strips marked `data-tauri-drag-region` move the window.
//
// A vault's page is in a frame of the window (session.js) and runs to its top edge too: its sidebar keeps the band under
// the window's buttons, and its note's header is beside them. Tauri moves the window only from its top page, so a frame
// does it itself, as Tauri would: `data-tauri-drag-region` moves the window from that element, `deep` from anything in it
// but a control, and `false` never.
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

const CONTROL = 'a, button, input, select, textarea, label, summary, [contenteditable=""], [contenteditable="true"], [role="button"], [role="menuitem"]';

/** Whether a press at `target` moves the window. */
export function dragsWindow(target) {
  for (let node = target; node && node.nodeType === 1; node = node.parentElement) {
    const region = node.getAttribute('data-tauri-drag-region');
    if (region === 'false') return false;
    if (region === 'deep') {
      const control = target.closest(CONTROL);
      return !(control && node.contains(control));
    }
    if (region !== null) return node === target;
  }
  return false;
}

function dragFromFrame() {
  document.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || !dragsWindow(e.target)) return;
    e.preventDefault();
    void invoke(e.detail === 2 ? 'plugin:window|internal_toggle_maximize' : 'plugin:window|start_dragging').catch(() => {});
  });
}

export function setUpTitleBar() {
  if (!/Mac/.test(navigator.platform) || !window.__TAURI_INTERNALS__) return;
  const root = document.documentElement;
  root.dataset.titlebar = 'overlay';
  if (window.parent !== window) dragFromFrame();
  const win = getCurrentWindow();
  const check = async () => {
    try {
      root.toggleAttribute('data-fullscreen', await win.isFullscreen());
    } catch {
      // not in the app (a test page): the room stays
    }
  };
  window.addEventListener('resize', check);
  check();
}
