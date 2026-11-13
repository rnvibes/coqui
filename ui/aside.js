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
  const show = (selected) => {
    for (const [id] of ASIDE_TABS) {
      tabs[id].setAttribute('aria-selected', String(id === selected));
      pages[id].hidden = id !== selected;
    }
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
  pages.files.append(fileExplorer(onFile));
  aside.append(bar, ...ASIDE_TABS.map(([id]) => pages[id]));
  show('notes');
  return { aside, pages, show };
}

/**
 * A file explorer starting at the current working directory; folders load when first opened. The top
 * of the list is `.` (read this folder again) and `..` (make the folder above it the top).
 */
function fileExplorer(onFile) {
  const root = el('div', '', { className: 'file-explorer' });
  const fill = (ul, entries) => {
    for (const entry of entries) {
      const li = el('li');
      const row = el('span');
      row.append(icon(entry.is_dir ? 'folder' : 'file'), ' ', entry.name);
      li.append(row);
      if (!entry.is_dir) row.addEventListener('click', () => onFile(entry));
      if (entry.is_dir) {
        let sub = null;
        row.addEventListener('click', async () => {
          if (!sub) {
            sub = el('ul');
            li.append(sub);
            try {
              fill(sub, (await invoke('list_dir', { path: entry.path })).entries);
            } catch (e) {
              sub.append(el('li', String(e)));
            }
          } else {
            sub.hidden = !sub.hidden;
          }
          row.firstChild.className = `ph ph-folder${sub.hidden ? '' : '-open'}`;
        });
      }
      ul.append(li);
    }
  };
  const top = el('ul');
  root.append(top);
  const open = async (path) => {
    let listing;
    try {
      listing = await invoke('list_dir', { path });
    } catch (e) {
      top.replaceChildren(el('li', String(e)));
      return;
    }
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
    fill(top, listing.entries);
  };
  open(null);
  return root;
}
