// The aside: a tab bar across the top, and a mini page for each tab. Only the page of the
// selected tab is shown. A tab's page is its own element, so what it holds never touches
// another's.

import { el } from './dom.js';

/** The tabs, in order: an id and what the tab says. */
export const ASIDE_TABS = [
  ['notes', 'Notes'],
  ['import', 'Import'],
];

/**
 * Build the aside. `pages` has one `<section>` for each tab id, for the caller to fill; `show(id)`
 * selects a tab. The Notes tab is shown first.
 */
export function buildAside() {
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
  pages.import.append(el('p', 'Not implemented.'));
  aside.append(bar, ...ASIDE_TABS.map(([id]) => pages[id]));
  show('notes');
  return { aside, pages, show };
}
