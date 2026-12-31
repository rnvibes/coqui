// The split: the note page, and a second one beside it (`:vsp`, and the Side by Side button) or under it (`:sp`).
//
// The second pane is the page itself in a frame (`index.html?pane`), as each vault is (session.js), so it has an editor, a
// Vim, a history and a modeline of its own. The first pane is the vault's page, which has the one sidebar, and owns the
// split: it opens and closes the second, says which of the two has the focus, and passes on what one must know of the other.
//
// Whoever waits: the first may wait for the second (to save, before it closes), never the other way round. What the second
// asks of the first (`forSecond`) is asked and not waited for, so that the two queues never wait on each other.
import { el } from './dom.js';
import { pageState } from './ui-store.js';

const SIZE = { columns: 'note.split', rows: 'note.split.rows' };

/**
 * `self` is the first pane's page: `save()`, `leaving()` (what is on show, for `take`), `take(left)`, `focus()` and `key(e)`.
 * `onChange` is called when the split opens, closes, or its focus moves.
 */
export function createPanes({ root, enqueue, self, setMessage, onChange }) {
  let split = null; // { dir, frame, bar, page, start }: `page` is the second pane's, once it has been drawn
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
    root.dataset.split = dir;
    split.bar.setAttribute('aria-orientation', dir === 'columns' ? 'vertical' : 'horizontal');
    setSize(Number.parseFloat(pageState.get(SIZE[dir], '50')) || 50, false);
  }

  function buildBar() {
    const bar = el('div', '', { className: 'pane-bar', role: 'separator', tabIndex: 0, title: 'Drag to resize; double-click to centre' });
    bar.addEventListener('pointerdown', (e) => {
      e.preventDefault();
      bar.setPointerCapture(e.pointerId);
      root.classList.add('pane-dragging');
      const from = self.box();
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
    second = Boolean(split && onSecond);
    if (split) root.dataset.paneFocus = second ? 'second' : 'first';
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
    split = { dir, frame, bar: buildBar(), page: null, start: { ...self.leaving(), title }, at: 50 };
    setDir(dir);
    root.append(split.bar, frame);
    focus(true);
    onChange();
  }

  /** Take the second pane away. What it holds is saved, or let go, before this. */
  function drop() {
    if (!split) return;
    const { frame, bar, page } = split;
    split = null;
    bar.remove();
    // it stays a moment, out of sight, to take back what it listens to: a frame that is gone runs nothing more
    frame.classList.add('pane-gone');
    page?.dispose();
    setTimeout(() => frame.remove(), 500);
    delete root.dataset.split;
    delete root.dataset.paneFocus;
    second = false;
    onChange();
  }

  /** Save what the second pane holds. False when it could not be saved, and the reason is shown there. */
  async function settle() {
    return !split?.page || (await split.page.prepare()) !== false;
  }

  /** Close a pane, its note saved first. When it is the first, the page takes on what the second has, which is the one that stays. */
  async function close(theSecond) {
    if (!split) return;
    if (!(await settle())) return focus(true);
    if (theSecond || !split.page) {
      drop();
      return self.focus();
    }
    if (!(await self.save())) return focus(false);
    const left = split.page.leaving();
    drop();
    await self.take(left);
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
      page.setFocused(second);
      page.begin(split.start);
      if (second) focus(true);
    },
  };
}
