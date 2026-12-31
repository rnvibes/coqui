// The split: the note page, and a second one beside it (`:vsp`, and the Side by Side button) or under it (`:sp`).
//
// The second pane is the page itself in a frame (`index.html?pane`), as each vault is (session.js), so it has an editor, a
// Vim, a history and a modeline of its own. The first pane is the vault's page, which has the one sidebar, and owns the
// split: it opens and closes the second, says which of the two has the focus, and passes on what one must know of the other.
//
// Whoever waits: the first may wait for the second (to save, before it closes), never the other way round. What the second
// asks of the first (`forPane` in note.js) is asked and not waited for, so that the two queues never wait on each other.
import { el } from './dom.js';
import { pageState } from './ui-store.js';

const READY_MS = 1500; // a pane not drawn by then is shown as it is, with whatever it has to say

/** Move `parts` by the pixels `x`, `y`: in from there, or `out` to there. Only they move, so no text is laid out again on the way. */
function slide(parts, { x, y }, out = false) {
  if (window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return Promise.resolve();
  const away = { transform: `translate(${x}px, ${y}px)` };
  const steps = out ? [{ transform: 'none' }, away] : [away, { transform: 'none' }];
  const timing = { duration: out ? 170 : 240, easing: out ? 'cubic-bezier(0.4, 0, 1, 1)' : 'cubic-bezier(0.16, 1, 0.3, 1)', fill: out ? 'forwards' : 'none' };
  return Promise.all(parts.map((part) => part.animate(steps, timing).finished)).catch(() => {});
}

const SIZE = { columns: 'note.split', rows: 'note.split.rows' };

/**
 * `self` is the first pane's page: `save()`, `leaving()` (what is on show, for `take`), `take(left)`, `focus()`, `openNote(title)`
 * and `shown()`, the element on show.
 * `onChange` is called when the split opens, closes, or its focus moves.
 */
export function createPanes({ root, enqueue, self, setMessage, onChange }) {
  let split = null; // { dir, frame, bar, page, start, at, shown }: `page` is the second pane's, once there is one; `shown` once it is in the row
  let second = false; // the second pane has the focus

  function setSize(percent, keep = true) {
    if (!split) return;
    const at = Math.min(80, Math.max(20, Math.round(percent * 10) / 10));
    split.at = at;
    root.style.setProperty('--pane-first', `${at}fr`);
    root.style.setProperty('--pane-second', `${100 - at}fr`);
    split.bar.setAttribute('aria-valuenow', String(Math.round(at)));
    if (keep) pageState.set(SIZE[split.dir], at);
  }

  /** `columns` is side by side, `rows` one over the other. */
  function setDir(dir) {
    split.dir = dir;
    if (split.shown) root.dataset.split = dir;
    split.bar.setAttribute('aria-orientation', dir === 'columns' ? 'vertical' : 'horizontal');
    setSize(Number.parseFloat(pageState.get(SIZE[dir], '50')) || 50, false);
  }

  function buildBar() {
    const bar = el('div', '', { className: 'pane-bar', role: 'separator', tabIndex: 0, title: 'Drag to resize; double-click to centre' });
    bar.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      bar.setPointerCapture(e.pointerId);
      root.classList.add('pane-dragging');
      const from = self.shown().getBoundingClientRect();
      const to = split.frame.getBoundingClientRect();
      const move = (ev) => {
        if (!split) return;
        const [at, start, end] = split.dir === 'columns' ? [ev.clientX, from.left, to.right] : [ev.clientY, from.top, to.bottom];
        setSize(((at - start) / (end - start)) * 100, false);
      };
      const up = () => {
        bar.removeEventListener('pointermove', move);
        for (const name of ['pointerup', 'pointercancel']) bar.removeEventListener(name, up);
        root.classList.remove('pane-dragging');
        if (split) setSize(split.at);
      };
      bar.addEventListener('pointermove', move);
      for (const name of ['pointerup', 'pointercancel']) bar.addEventListener(name, up);
    });
    bar.addEventListener('dblclick', () => setSize(50));
    bar.addEventListener('keydown', (e) => {
      const step = (split?.dir === 'columns' ? { ArrowLeft: -2, ArrowRight: 2 } : { ArrowUp: -2, ArrowDown: 2 })[e.key];
      if (!step) return;
      e.preventDefault();
      setSize(split.at + step);
    });
    return bar;
  }

  /** Which pane has the focus, as it is told by a press or the keyboard; `move` puts the cursor there too. */
  function focus(onSecond, move = true) {
    const was = second;
    second = Boolean(split?.shown && onSecond);
    if (split?.shown) root.dataset.paneFocus = second ? 'second' : 'first';
    if (split?.page) split.page.setFocused(second);
    if (move) {
      if (second) {
        split.frame.contentWindow?.focus();
        split.page?.focusPane();
      } else {
        window.focus();
        if (document.activeElement === split?.frame) split.frame.blur();
        self.focus();
      }
    }
    if (was !== second) onChange();
  }

  /** Open the second pane on the note on show, or on the one titled `title`. */
  async function open(dir, title = '') {
    if (split) {
      const turned = split.dir !== dir;
      setDir(dir);
      if (title) {
        const other = !second;
        focus(other);
        if (other) split.page?.openNote(title);
        else enqueue(() => self.openNote(title));
      } else if (!turned) setMessage('There are two panes already.');
      return;
    }
    if (!(await self.save())) return;
    const vault = new URLSearchParams(location.search).get('vault');
    const page = location.pathname.includes('/harness/') ? '../index.html' : './index.html';
    const frame = el('iframe', '', { className: 'pane-frame', title: 'Second pane', src: `${page}?pane=1${vault ? `&vault=${encodeURIComponent(vault)}` : ''}` });
    split = { dir, frame, bar: buildBar(), page: null, start: { ...self.leaving(), title }, at: 50, shown: false };
    setDir(dir);
    root.append(frame);
    onChange();
    const mine = split;
    setTimeout(() => show(mine), READY_MS);
  }

  /** The second pane's note is drawn: make room for it, and slide it in. */
  function show(opened) {
    if (split !== opened || opened.shown) return;
    opened.shown = true;
    root.insertBefore(opened.bar, opened.frame);
    setDir(opened.dir);
    focus(true);
    void slide([opened.bar, opened.frame], beyond(opened));
  }

  /** How far a pane is from being out of sight past its own edge. */
  function beyond({ dir, frame }) {
    const { width, height } = frame.getBoundingClientRect();
    return dir === 'columns' ? { x: width + 8, y: 0 } : { x: 0, y: height + 8 };
  }

  /**
   * Take the second pane away. What it holds is saved, or let go, before this. It slides out over the first, which has the
   * room at once; `quietly`, it is only gone (the first has just taken its place, or the vault is closing).
   */
  function drop(quietly = false) {
    if (!split) return;
    const gone = split;
    const { frame, bar, page, shown } = gone;
    const box = frame.getBoundingClientRect();
    const from = root.getBoundingClientRect();
    split = null;
    second = false;
    page?.setFocused(false); // the menu is not for it on its way out
    bar.remove();
    delete root.dataset.split;
    delete root.dataset.paneFocus;
    onChange();
    // it stays a moment, out of sight, to take back what it listens to: a frame that is gone runs nothing more
    const leave = () => {
      frame.classList.add('pane-gone');
      page?.dispose();
      setTimeout(() => frame.remove(), 500);
    };
    if (quietly || !shown) return leave();
    frame.classList.add('pane-leaving');
    Object.assign(frame.style, { left: `${box.left - from.left}px`, top: `${box.top - from.top}px`, width: `${box.width}px`, height: `${box.height}px` });
    void slide([frame], beyond(gone), true).then(leave);
  }

  /** Save what the second pane holds. False when it could not be saved: the reason is shown there, and it has the focus. */
  async function settle() {
    if (!split?.page || (await split.page.prepare()) !== false) return true;
    focus(true);
    return false;
  }

  /** Close a pane, its note saved first. When it is the first, the page takes on what the second has, which is the one that stays. */
  async function close(theSecond) {
    if (!split) return;
    if (!(await settle())) return;
    if (theSecond || !split.page) {
      drop();
      return self.focus();
    }
    if (!(await self.save())) return focus(false);
    // the second stays in view until the first shows what it has: the first's old note is not seen again
    await self.take(split.page.leaving());
    const was = split.frame.getBoundingClientRect();
    drop(true);
    const now = self.shown().getBoundingClientRect();
    void slide([self.shown()], { x: was.left - now.left, y: was.top - now.top }); // from where it was
    self.focus();
  }

  /** Close the pane without the focus. */
  const only = () => close(!second);

  /** Ctrl-W, then `k`. Says whether it is a key of the split. */
  function windowKey(k) {
    if (k === 'v') enqueue(() => open('columns'));
    else if (k === 's') enqueue(() => open('rows'));
    else if (k === 'w' || k === 'p') split && focus(!second);
    else if (k === 'h' || k === 'l') split?.dir === 'columns' && focus(k === 'l');
    else if (k === 'k' || k === 'j') split?.dir === 'rows' && focus(k === 'j');
    else if (k === 'q' || k === 'c') enqueue(() => close(second));
    else if (k === 'o') enqueue(only);
    else return false;
    return true;
  }

  return {
    open,
    close,
    only,
    drop,
    settle,
    focus,
    windowKey,
    isOpen: () => Boolean(split),
    /** Whether the second pane has the focus. */
    onSecond: () => second,
    /** The second pane's page, if there is one drawn. */
    page: () => split?.page ?? null,
    /** The second pane's page, where what is asked for is to go there; its frame then has the keyboard. */
    active: () => {
      if (!second || !split?.page) return null;
      split.frame.contentWindow?.focus();
      return split.page;
    },
    frame: () => split?.frame ?? null,
    /** The second pane's page has been drawn: show in it what it was opened for. */
    attach(page, frame) {
      if (!split || split.frame !== frame) return page.dispose(); // closed before it was drawn
      split.page = page;
      const mine = split;
      void page.begin(split.start).then(() => show(mine));
    },
  };
}
