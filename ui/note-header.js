// The header of a note being read, and the menu in it. The header is a row of the page that stays at the top of the view: it
// takes its own room whether or not its bar is shown, so nothing moves.
import { el, icon } from './dom.js';

const HOVER_MS = 3000;

/** A button with a list of actions under it. `items()`, asked each time it opens, gives `[label, icon, act]`s. */
export function createNoteMenu(items) {
  const button = el('button', '', { type: 'button', className: 'side-btn', title: 'Note menu', ariaLabel: 'Note menu', ariaExpanded: 'false' });
  button.append(icon('dots-three'));
  const list = el('div', '', { className: 'note-menu-list', popover: 'auto' });
  button.popoverTargetElement = list;
  list.addEventListener('beforetoggle', (e) => {
    const opens = e.newState === 'open';
    button.ariaExpanded = String(opens);
    menu.classList.toggle('open', opens);
    list.replaceChildren();
    if (!opens) return;
    for (const [label, name, act] of items()) {
      const b = el('button', '', { type: 'button' });
      b.append(icon(name), ` ${label}`);
      b.addEventListener('click', () => {
        close();
        act();
      });
      list.append(b);
    }
    const at = button.getBoundingClientRect();
    list.style.top = `${at.bottom + 4}px`;
    list.style.right = `${document.documentElement.clientWidth - at.right}px`;
  });
  const menu = el('note-menu');
  menu.append(button, list);
  const isOpen = () => menu.classList.contains('open');
  function close() {
    if (isOpen()) list.hidePopover();
  }
  return {
    el: menu,
    isOpen,
    close,
    /** Shown only when it has something in it. */
    paint() {
      close();
      menu.hidden = items().length === 0;
    },
  };
}

/**
 * The bar in the header `host`: room for what a kind of note puts there (`slot`), the edit button, and the menu. It is shown
 * while the pointer is on the header, or once it has been on the text for a while, until it leaves the note.
 */
export function createNoteHeader({ host, viewEl, textEl, canEdit, onEdit, menuItems }) {
  const slot = el('div', '', { className: 'note-bar-slot' });
  const edit = el('button', '', { type: 'button', className: 'side-btn', title: 'Edit this note (i)', ariaLabel: 'Edit note' });
  edit.append(icon('note-pencil'));
  edit.addEventListener('click', () => onEdit());
  const menu = createNoteMenu(menuItems);
  const bar = el('div', '', { className: 'note-bar' });
  bar.append(slot, edit, menu.el);
  host.append(bar);

  let timer = 0;
  const stop = () => {
    clearTimeout(timer);
    timer = 0;
  };
  const hide = () => {
    stop();
    bar.classList.remove('shown');
  };
  textEl.addEventListener('pointerenter', () => {
    if (!timer) timer = setTimeout(() => bar.classList.add('shown'), HOVER_MS);
  });
  textEl.addEventListener('pointerleave', () => {
    // once it is shown, only leaving the note puts it away
    if (!bar.classList.contains('shown')) stop();
  });
  viewEl.addEventListener('pointerleave', hide);

  let of = null;
  return {
    slot,
    menuOpen: menu.isOpen,
    closeMenu: menu.close,
    paint(noteId) {
      if (of !== noteId) hide();
      of = noteId;
      edit.hidden = !canEdit();
      menu.paint();
    },
  };
}
