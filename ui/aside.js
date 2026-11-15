// The aside: a tab bar across the top, and a mini page for each tab. Only the page of the
// selected tab is shown. A tab's page is its own element, so what it holds never touches
// another's.

import { invoke } from '@tauri-apps/api/core';
import { el, icon } from './dom.js';

/** The tabs, in order: an id and what the tab says. */
export const ASIDE_TABS = [
  ['notes', 'Notes'],
  ['files', 'Files'],
];

/**
 * Build the aside. `onFile(entry)` is called when a file in the Files tab is clicked, `onTab(id)` when a tab is. `pages` has one `<section>` for each tab id, for the caller to fill; `show(id)`
 * selects a tab. The Notes tab is shown first.
 */
export function buildAside(onFile = () => {}, onTab = () => {}) {
  const aside = el('aside');
  const bar = el('nav', '', { role: 'tablist' });
  const tabs = {};
  const pages = {};
  const files = fileExplorer(onFile);
  const show = (selected) => {
    for (const [id] of ASIDE_TABS) {
      tabs[id].setAttribute('aria-selected', String(id === selected));
      pages[id].hidden = id !== selected;
    }
    if (selected === 'files') void files.refresh();
  };
  for (const [id, label] of ASIDE_TABS) {
    tabs[id] = el('button', label, { type: 'button', role: 'tab' });
    tabs[id].addEventListener('click', () => {
      show(id);
      onTab(id);
    });
    pages[id] = el('section', '', { role: 'tabpanel' });
    bar.append(tabs[id]);
  }
  pages.files.append(files.root);
  window.addEventListener('focus', () => {
    if (!pages.files.hidden) void files.refresh();
  });
  const resizer = el('div', '', { className: 'aside-resizer', 'aria-hidden': 'true' });
  resizer.addEventListener('pointerdown', (e) => {
    const app = aside.parentElement;
    if (!app) return;
    e.preventDefault();
    resizer.setPointerCapture(e.pointerId);
    const startX = e.clientX;
    const startWidth = aside.getBoundingClientRect().width;
    const onMove = (ev) => {
      const min = 180;
      const max = Math.max(min, Math.round(window.innerWidth * 0.6));
      const next = Math.min(max, Math.max(min, Math.round(startWidth + (ev.clientX - startX))));
      app.style.setProperty('--aside-width', `${next}px`);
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
  aside.append(bar, ...ASIDE_TABS.map(([id]) => pages[id]), resizer);
  show('notes');
  return { aside, pages, show };
}

/**
 * A file explorer starting at the current working directory; folders load when first opened. The top
 * of the list is `.` (read this folder again) and `..` (make the folder above it the top).
 */
function fileExplorer(onFile) {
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
