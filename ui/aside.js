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
 * Build the aside. `onFile(entry)` is called when a file in the Files tab is clicked. `pages` has one `<section>` for each tab id, for the caller to fill; `show(id)`
 * selects a tab. The Notes tab is shown first.
 */
export function buildAside(onFile = () => {}) {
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
    tabs[id].addEventListener('click', () => show(id));
    pages[id] = el('section', '', { role: 'tabpanel' });
    bar.append(tabs[id]);
  }
  pages.files.append(fileExplorer(onFile));
  aside.append(bar, ...ASIDE_TABS.map(([id]) => pages[id]));
  show('notes');
  return { aside, pages, show };
}

/** A file explorer starting at the current working directory; folders load when first opened. */
function fileExplorer(onFile) {
  const root = el('div', '', { className: 'file-explorer' });
  const list = async (ul, path) => {
    let entries = [];
    try {
      entries = await invoke('list_dir', { path });
    } catch (e) {
      ul.append(el('li', String(e)));
      return;
    }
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
            await list(sub, entry.path);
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
  list(top, null);
  return root;
}
