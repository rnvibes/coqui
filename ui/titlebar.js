// On macOS the window has no title bar of its own: the page runs to the top edge and the window's buttons sit over the top
// of the sidebar (`titleBarStyle: "Overlay"` in tauri.conf.json). The page leaves room for them, except in full screen,
// where macOS hides them; the strips marked `data-tauri-drag-region` move the window.
import { getCurrentWindow } from '@tauri-apps/api/window';

export function setUpTitleBar() {
  if (!/Mac/.test(navigator.platform) || !window.__TAURI_INTERNALS__) return;
  const root = document.documentElement;
  root.dataset.titlebar = 'overlay';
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
