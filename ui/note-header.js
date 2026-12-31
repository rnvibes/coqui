// The header of a note being read: a bar with its title and its menu. The header is a row of the page that stays at the top of
// the view: it takes its own room whether or not its bar is shown, so nothing moves.
import { el, icon } from './dom.js';

const HOVER_MS = 3000;

/** A button with a list of actions under it. `items()`, asked each time it opens, gives `[label, icon, act]`s. */
export function createNoteMenu(items) {
  const button = el('button', '', { type: 'button', className: 'note-header-btn', title: 'Note menu', ariaLabel: 'Note menu', ariaExpanded: 'false' });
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

const ICON_NAME = /^[a-z0-9-]+$/;

/** The Phosphor icon of a note, chosen as the sidebar chooses it (`list_notes_in`). One whose icon is a picture has the plain one. */
export function noteIcon({ id, media, fields, content_type: type }) {
  const field = (name) => fields.find((f) => f.name === name)?.text.trim();
  if (field('coqui:kind') === 'component') return 'puzzle-piece';
  if (type === 'vnd.note-keyring') return 'keyhole'; // a keyring is marked so in every list (design/KEYRING.design.md)
  const given = (id?.startsWith('builtin:') ? field('coqui:system-icon') : undefined) ?? field('icon') ?? '';
  const name = given.startsWith('icon:') ? given.slice(5).trim() : '';
  if (ICON_NAME.test(name)) return name;
  return media ? 'image' : 'note';
}

/**
 * The bar in the header `host`: its icon buttons in one row on its left, Side by Side first and then `<note-header-menu>`,
 * so they follow on from the sidebar's own row of icons; room for what a kind of note puts there (`slot`); and the note's
 * title, then its icon, on its right. It is shown while the pointer is
 * on the header, or once it has been on the text for a while, until it leaves the note.
 */
export function createNoteHeader({ host, viewEl, textEl, menuItems, sessionActions = null, onUnlock = null, onSource = null, onSplit = null }) {
  const slot = el('div', '', { className: 'note-bar-slot' });
  const headerMenu = el('note-header-menu');
  const menu = createNoteMenu(menuItems);
  const bar = el('div', '', { className: 'note-bar' });
  const title = el('strong', '', { className: 'note-header-title' });
  title.setAttribute('data-tauri-drag-region', 'false'); // its text is selected, not dragged

  let transfer = null;
  if (sessionActions) {
    const capture = el('button', '', { type: 'button', className: 'note-header-btn', title: 'Quick Capture', ariaLabel: 'Quick Capture' });
    capture.append(icon('note-pencil'));
    capture.addEventListener('click', () => sessionActions.onCapture());

    transfer = el('button', '', { type: 'button', className: 'note-header-btn', title: 'Transfer notes between vaults', ariaLabel: 'Transfer notes between vaults', disabled: true });
    transfer.append(icon('arrows-left-right'));
    transfer.addEventListener('click', () => sessionActions.onTransfer());

    const shortcut = el('button', '', { type: 'button', className: 'note-header-btn', title: 'Quick Capture shortcut settings', ariaLabel: 'Quick Capture shortcut settings' });
    shortcut.append(icon('keyboard'));
    shortcut.addEventListener('click', () => sessionActions.onShortcut());

    headerMenu.append(capture, transfer, shortcut);
  }

  // The lock: a note is read locked, and unlocked is edited in place. It is not in the bar, which fades: it is always there.
  // (Its other half, open, is at the top of the editor, in the same corner.)
  const lock = el('button', '', { type: 'button', className: 'note-header-btn note-edit-lock', title: 'Locked. Click to unlock and edit (A)', ariaLabel: 'Unlock to edit', hidden: true });
  lock.append(icon('lock-simple'));
  if (onUnlock) lock.addEventListener('click', () => onUnlock());

  // Beside it: the note as the Rana text it is written in, for a note written in Rana.
  const source = el('button', '', { type: 'button', className: 'note-header-btn note-source', title: 'The note as plain Rana text (Cmd+Shift+I)', ariaLabel: 'Plain Rana text', hidden: true });
  source.append(icon('code'));
  if (onSource) source.addEventListener('click', () => onSource());

  // Side by Side: a second pane; with one open, it closes the pane without the focus. The editor's head has it too.
  const split = el('button', '', { type: 'button', className: 'note-header-btn note-split-toggle', ariaLabel: 'Side by Side', ariaPressed: 'false', hidden: true });
  split.append(icon('columns'));
  if (onSplit) split.addEventListener('click', () => onSplit());

  headerMenu.append(menu.el);
  bar.append(split, headerMenu, slot, title);
  host.append(lock, source, bar);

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
    menu: headerMenu,
    setTitle(text, iconName) {
      title.replaceChildren(`${text} `, icon(iconName));
      title.title = text;
      title.hidden = !text;
    },
    /** Whether the note on the page can be unlocked and edited in place, and whether its text is another thing to see. */
    setCanUnlock(can, hasSource) {
      lock.hidden = !onUnlock || !can;
      source.hidden = !onSource || !can || !hasSource;
    },
    /** Whether there can be a second pane; `on` when there is. */
    setSplit(can, on) {
      split.hidden = !onSplit || !can;
      split.setAttribute('aria-pressed', String(on));
      split.title = on ? 'Close the other pane (:only)' : 'Side by Side: a second pane (:vsp)';
    },
    setCanTransfer(canTransfer) {
      if (transfer) transfer.disabled = !canTransfer;
    },
    menuOpen: menu.isOpen,
    closeMenu: menu.close,
    paint(noteId) {
      if (of !== noteId) hide();
      of = noteId;
      menu.paint();
    },
  };
}
