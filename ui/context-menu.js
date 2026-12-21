// A right-click menu: a short list of actions at the pointer. One is open at a time; it closes on a choice, Escape,
// a press outside it (the popover does these), or a scroll. Styled as the note menu is (`.note-menu-list`).
// An item with `items` opens a menu of its own beside it, on hover, a press, or the right arrow; the left arrow closes it.
import { el, icon } from './dom.js';

let open = null;

/**
 * Shows `items` (`{ label, icon, act, disabled?, danger?, title? }`, `{ label, icon, items }` for a submenu, or `'-'` for
 * a rule) with its corner at (`x`, `y`).
 */
export function openContextMenu(x, y, items) {
  if (open?.isConnected) open.hidePopover();
  const root = el('div', '', { className: 'note-menu-list context-menu', popover: 'auto', role: 'menu' });
  const lists = [root]; // the menus open, the root first and the innermost last: the arrows move in the innermost

  /** Close the submenus inside `list`'s, so it is the innermost. */
  const closeBelow = (list) => {
    while (lists.length > 1 && lists.at(-1) !== list) {
      const sub = lists.pop();
      if (sub.matches(':popover-open')) sub.hidePopover();
      sub.remove();
      sub.owner?.setAttribute('aria-expanded', 'false');
    }
  };

  /** Open the submenu of `button` (in `list`) beside it, and with `focus` move into it. */
  const openSub = (list, button, subItems, focus) => {
    if (lists.at(-1).owner === button) return focus && lists.at(-1).querySelector('button:not(:disabled)')?.focus();
    closeBelow(list);
    // inside the menu it comes from, so the popover is nested in it, and that one stays open
    const sub = el('div', '', { className: 'note-menu-list context-menu context-submenu', popover: 'auto', role: 'menu' });
    sub.owner = button;
    fill(sub, subItems);
    list.append(sub);
    lists.push(sub);
    button.setAttribute('aria-expanded', 'true');
    sub.showPopover();
    place(sub, button.getBoundingClientRect());
    if (focus) sub.querySelector('button:not(:disabled)')?.focus();
  };

  function fill(list, entries) {
    for (const item of entries) {
      if (item === '-') {
        list.append(el('hr'));
        continue;
      }
      const b = el('button', '', { type: 'button', role: 'menuitem', disabled: !!item.disabled });
      if (item.title) b.title = item.title;
      if (item.danger) b.classList.add('danger');
      b.append(icon(item.icon), ` ${item.label}`);
      if (item.items) {
        b.setAttribute('aria-haspopup', 'menu');
        b.setAttribute('aria-expanded', 'false');
        b.append(icon('caret-right'));
        b.lastChild.classList.add('context-menu-caret');
        b.addEventListener('mouseenter', () => openSub(list, b, item.items, false));
        b.addEventListener('click', () => openSub(list, b, item.items, true));
      } else {
        b.addEventListener('mouseenter', () => closeBelow(list));
        b.addEventListener('click', () => {
          root.hidePopover();
          item.act();
        });
      }
      list.append(b);
    }
  }

  fill(root, items);
  root.addEventListener('toggle', (e) => {
    if (e.newState === 'closed') {
      root.remove();
      document.removeEventListener('keydown', onKey, true);
      if (open === root) open = null;
    }
  });
  // Nothing in it is focused when it opens, so a selection on the page is left as it is (focus can take it);
  // a press on an item does not take it either. The arrows move into the list.
  root.addEventListener('mousedown', (e) => e.preventDefault());
  const onKey = (e) => {
    const list = lists.at(-1);
    const buttons = [...list.querySelectorAll(':scope > button:not(:disabled)')];
    const i = buttons.indexOf(document.activeElement);
    if (e.key === 'ArrowDown') buttons[(i + 1) % buttons.length]?.focus();
    else if (e.key === 'ArrowUp') buttons[(i - 1 + buttons.length) % buttons.length]?.focus();
    else if (e.key === 'ArrowRight' && buttons[i]?.getAttribute('aria-haspopup')) buttons[i].click();
    else if ((e.key === 'ArrowLeft' || e.key === 'Escape') && list !== root) {
      const owner = list.owner;
      closeBelow(lists.at(-2));
      owner.focus();
    } else return;
    e.preventDefault();
    e.stopPropagation(); // an Escape that closes a submenu leaves the menu open
  };
  document.addEventListener('keydown', onKey, true);
  document.body.append(root);
  open = root;
  root.showPopover();
  // kept on the screen: flipped to the other side of the pointer where it would run off
  const { width, height } = root.getBoundingClientRect();
  const { clientWidth: w, clientHeight: h } = document.documentElement;
  root.style.left = `${Math.max(0, x + width > w ? x - width : x)}px`;
  root.style.top = `${Math.max(0, y + height > h ? y - height : y)}px`;
}

/** A submenu beside the item it opens from (`at`): on its right, or its left where it would run off the screen. */
function place(sub, at) {
  const { width, height } = sub.getBoundingClientRect();
  const { clientWidth: w, clientHeight: h } = document.documentElement;
  sub.style.left = `${Math.max(0, at.right + width > w ? at.left - width : at.right)}px`;
  sub.style.top = `${Math.max(0, Math.min(at.top - 4, h - height))}px`;
}
