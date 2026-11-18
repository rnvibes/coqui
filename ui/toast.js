import { el } from './dom.js';

/**
 * A toast: a line of text shown briefly at a point, then gone. At the pointer unless it is told where; the point is in pixels
 * from the top left of the window. A click on it puts it away at once.
 */
const SHOWN_MS = 3500;
const FADE_MS = 250;
const OFFSET = 12; // from the pointer, so the toast is not under it
const EDGE = 8; // the least it keeps from the window's edge

let pointer = null; // where the pointer was last seen, { x, y }

/** Remember where the pointer is, so a toast can appear there. Once is enough. */
export function trackPointer(win = window) {
  if (trackPointer.done) return;
  trackPointer.done = true;
  win.addEventListener('pointermove', (e) => (pointer = { x: e.clientX, y: e.clientY }), { passive: true });
}

/** Where a toast `width` by `height` goes: the given point as it is, else beside the pointer, else the middle of the window. Always inside the window. */
export function toastPlace({ x, y }, size, view, seen = pointer) {
  let left;
  let top;
  if (Number.isFinite(x) && Number.isFinite(y)) {
    [left, top] = [x, y];
  } else if (seen) {
    [left, top] = [seen.x + OFFSET, seen.y + OFFSET];
  } else {
    [left, top] = [(view.width - size.width) / 2, (view.height - size.height) / 2];
  }
  const most = (room, own) => Math.max(EDGE, room - own - EDGE);
  return { left: Math.min(Math.max(EDGE, left), most(view.width, size.width)), top: Math.min(Math.max(EDGE, top), most(view.height, size.height)) };
}

/** Show `{ text, x?, y? }`. Gives the element, which is gone after a few seconds. */
export function showToast({ text, x, y }, { doc = document, win = window } = {}) {
  const toast = el('div', String(text ?? ''), { className: 'toast' });
  toast.setAttribute('role', 'status');
  doc.body.append(toast);
  const box = toast.getBoundingClientRect();
  const at = toastPlace({ x, y }, { width: box.width, height: box.height }, { width: win.innerWidth, height: win.innerHeight });
  toast.style.left = `${at.left}px`;
  toast.style.top = `${at.top}px`;
  let timer = 0;
  const remove = () => {
    clearTimeout(timer);
    toast.classList.add('toast-going');
    setTimeout(() => toast.remove(), FADE_MS);
  };
  toast.addEventListener('click', remove);
  timer = setTimeout(remove, SHOWN_MS);
  return toast;
}
