// The asides, the bars down the sides of the page. Each is a panel that scrolls, the edge it has by the note, and a handle
// on that edge that sets its width. The left one has the rail of panels too (see sidebar.js, which fills it); the right one
// is that of a chat (see chat-side.js).

import { invoke } from './bridge.js';
import { el, icon } from './dom.js';

/** Build the aside at `side`, `left` or `right`: `rail` (the left one's) and `panel` are for the caller to fill. */
export function buildAside(side) {
  const aside = el('aside', '', { className: `aside-${side}` });
  const rail = el('div', '', { className: 'aside-rail' });
  const panel = el('section', '', { className: 'aside-panel' });
  const edge = el('div', '', { className: 'aside-edge' });
  const resizer = el('div', '', { className: 'aside-resizer', 'aria-hidden': 'true' });
  resizer.addEventListener('pointerdown', (e) => {
    const app = aside.parentElement;
    if (!app || aside.classList.contains('folded')) return;
    e.preventDefault();
    resizer.setPointerCapture(e.pointerId);
    const startX = e.clientX;
    const startWidth = aside.getBoundingClientRect().width;
    const onMove = (ev) => {
      const min = 180;
      const max = Math.max(min, Math.round(window.innerWidth * 0.6));
      const next = Math.min(max, Math.max(min, Math.round(startWidth + (side === 'left' ? ev.clientX - startX : startX - ev.clientX))));
      app.style.setProperty(`--aside-${side}-width`, `${next}px`);
    };
    const stop = () => {
      resizer.removeEventListener('pointermove', onMove);
      resizer.removeEventListener('pointerup', stop);
      resizer.removeEventListener('pointercancel', stop);
    };
    resizer.addEventListener('pointermove', onMove);
    resizer.addEventListener('pointerup', stop);
    resizer.addEventListener('pointercancel', stop);
  });
  // the room for the window's buttons, which moves the window (shown only where there are buttons to make room for)
  if (side === 'left') {
    const titlebar = el('div', '', { className: 'aside-titlebar' });
    titlebar.setAttribute('data-tauri-drag-region', '');
    aside.append(titlebar, rail);
  }
  // its bare background moves the window, as a title bar would (titlebar.js)
  if (side === 'left') aside.setAttribute('data-tauri-drag-region', 'background');
  aside.append(panel, edge, resizer);
  return { aside, rail, panel };
}

/**
 * A file explorer starting at the current working directory; folders load when first opened. The top
 * of the list is `.` (read this folder again) and `..` (make the folder above it the top).
 */
export function fileExplorer(onFile) {
  const root = el('div', '', { className: 'file-explorer' });
  const expanded = new Set();
  let currentPath = null;
  let activePath = null;

  const setActive = (row, path) => {
    activePath = path;
    root.querySelector('.active')?.classList.remove('active');
    row.classList.add('active');
  };

  const loadFolder = async (ul, path) => {
    try {
      await fill(ul, (await invoke('list_dir', { path })).entries);
    } catch (e) {
      ul.append(el('li', String(e)));
    }
  };

  const fill = async (ul, entries) => {
    const reopen = [];
    for (const entry of entries) {
      const li = el('li');
      const row = el('span');
      const isOpen = entry.is_dir && expanded.has(entry.path);
      if (entry.path === activePath) row.classList.add('active');
      row.append(icon(entry.is_dir ? (isOpen ? 'folder-open' : 'folder') : 'file'), ' ', entry.name);
      li.append(row);
      if (!entry.is_dir) {
        row.addEventListener('click', () => {
          setActive(row, entry.path);
          onFile(entry);
        });
      }
      if (entry.is_dir) {
        let sub = null;
        if (isOpen) {
          sub = el('ul');
          li.append(sub);
          reopen.push(loadFolder(sub, entry.path));
        }
        row.addEventListener('click', async () => {
          setActive(row, entry.path);
          if (!sub) {
            expanded.add(entry.path);
            sub = el('ul');
            li.append(sub);
            row.firstChild.className = 'ph ph-folder-open';
            await loadFolder(sub, entry.path);
          } else {
            sub.hidden = !sub.hidden;
            if (sub.hidden) expanded.delete(entry.path);
            else expanded.add(entry.path);
            row.firstChild.className = `ph ph-folder${sub.hidden ? '' : '-open'}`;
          }
        });
      }
      ul.append(li);
    }
    await Promise.all(reopen);
  };
  const top = el('ul');
  root.append(top);
  const open = async (path) => {
    if (path !== currentPath) expanded.clear();
    let listing;
    try {
      listing = await invoke('list_dir', { path });
    } catch (e) {
      top.replaceChildren(el('li', String(e)));
      return;
    }
    currentPath = listing.path;
    top.replaceChildren();
    const dots = [{ name: '.', path: listing.path }, ...(listing.parent === null ? [] : [{ name: '..', path: listing.parent }])];
    for (const dot of dots) {
      const li = el('li');
      const row = el('span', '', { title: dot.path });
      row.append(icon('folder-open'), ' ', dot.name);
      row.addEventListener('click', () => open(dot.path));
      li.append(row);
      top.append(li);
    }
    await fill(top, listing.entries);
  };
  void open(null);
  return { root, refresh: () => open(currentPath) };
}
