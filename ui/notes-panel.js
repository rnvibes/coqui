// The sidebar's Notes panel: a search box over the whole vault, every note in one list, and the tables of contents.
// A table of contents is a note tagged `TOC`; the panel shows its page, whose nested lists are the tree (a list item
// with a list under it folds), and whose `<note-index>` tags fill branches by themselves. The backend gives the list
// (`notes_panel_list`), what a search finds (`notes_panel_search`) and the tables of contents (`notes_panel_tocs`).
//
// What the panel was left as (the view, the order, whether the app's own notes are shown, the branches folded) is kept
// in the sidebar's state, which `save()` keeps.

import { el, icon } from './dom.js';

export const ALL = 'all';
const SEARCH_DELAY = 120;

/** `text` with the words a search found, which the backend puts between `\u2` and `\u3`, as `<mark>`s. */
export function marked(text) {
  const out = [];
  for (const [i, part] of text.split(/[\u0002\u0003]/).entries()) {
    if (!part) continue;
    out.push(i % 2 ? el('mark', part) : document.createTextNode(part));
  }
  return out;
}

/** Where a branch of a table of contents is, by the labels of the branches it is in: `Recipes/Soups`. */
export function branchPath(li) {
  const names = [];
  for (let at = li; at; at = at.parentElement?.closest('li')) {
    const head = [...at.childNodes].filter((n) => !(n.nodeType === 1 && /^(UL|OL|BUTTON)$/.test(n.tagName)));
    names.unshift(head.map((n) => n.textContent).join('').trim());
  }
  return names.join('/');
}

/** What a locked note's title shows in a list: the bullets of a password field, as many whatever the title. */
export const LOCKED_MASK = '[●●●●●●]';

function noteItem(n) {
  const li = el('li', '');
  if (n.icon_src) li.append(el('img', '', { className: 'note-icon', src: n.icon_src, alt: '' }));
  else li.append(icon(n.icon || (n.media ? 'image' : 'note')));
  const a = el('a', n.locked ? '' : n.label, { href: '#' });
  a.dataset.id = n.id;
  if (n.locked) {
    // a locked note's title is a row of bullets, always as many, until pointed at: it is known, but not to whoever is
    // looking over a shoulder. A screen reader reads the title.
    a.classList.add('locked-title');
    a.append(el('span', LOCKED_MASK, { className: 'locked-mask', ariaHidden: 'true' }), el('span', n.label, { className: 'locked-label' }));
  }
  li.append(' ', a);
  if (n.system) li.classList.add('system');
  return li;
}

function hitItem(h) {
  const li = noteItem({ ...h, label: h.label });
  li.classList.add('hit');
  if (h.snippet) li.append(el('div', '', { className: 'hit-snippet' }));
  li.querySelector('.hit-snippet')?.append(...marked(h.snippet));
  return li;
}

/**
 * The panel. `call` asks the app, `state` is the sidebar's state and `save()` keeps it, `decorate(target)` wires a
 * rendered page as the note view does, `getCurrentId()` is the note being read.
 */
export function createNotesPanel({ call, state, save, decorate, getCurrentId, setMessage }) {
  state.notesView ??= ALL;
  state.notesByTitle ??= false;
  state.notesSystem ??= false;

  const search = el('input', '', { type: 'search', placeholder: 'Search notes', className: 'notes-search', spellcheck: false });
  search.setAttribute('aria-label', 'Search notes');
  const view = el('select', '', { className: 'notes-view' });
  view.setAttribute('aria-label', 'Show');
  const order = el('button', '', { type: 'button', className: 'notes-order' });
  const system = el('button', '', { type: 'button', className: 'notes-system' });
  system.append(icon('gear-six'));
  const body = el('div', '', { className: 'notes-list-aside notes-panel-body' });
  const bar = el('div', '', { className: 'notes-panel-bar' });
  bar.append(view, order, system);
  const root = el('div', '', { className: 'notes-panel' });
  root.append(search, bar, body);

  let ticket = 0;
  let timer = null;
  let tocs = [];
  let tocTitles = null; // the titles the open table of contents links to, for a search inside it

  const paintControls = () => {
    order.replaceChildren(icon(state.notesByTitle ? 'sort-ascending' : 'clock-counter-clockwise'));
    order.title = state.notesByTitle ? 'By title (press for newest first)' : 'Newest first (press for by title)';
    order.setAttribute('aria-label', order.title);
    order.hidden = state.notesView !== ALL;
    system.title = state.notesSystem ? "Hide Coqui's own notes" : "Show Coqui's own notes";
    system.setAttribute('aria-label', system.title);
    system.setAttribute('aria-pressed', String(state.notesSystem));
    system.hidden = state.notesView !== ALL;
    view.replaceChildren(el('option', 'All notes', { value: ALL }), ...tocs.map((t) => el('option', t.label, { value: t.id })));
    view.value = state.notesView;
  };

  const list = (items) => {
    const ul = el('ul', '');
    ul.append(...items);
    body.replaceChildren(ul);
  };

  const empty = (text) => body.replaceChildren(el('p', text, { className: 'notes-empty' }));

  /** A table of contents: its page, with each branch made to fold. */
  async function showToc(id, mine) {
    const toc = await call('get_note', { id });
    const html = await call('render', { content: toc.content, contentType: toc.content_type, noteId: toc.id });
    if (mine !== ticket) return false;
    const page = el('div', '', { className: 'toc-page' });
    page.innerHTML = html;
    decorate(page);
    for (const li of page.querySelectorAll('li')) {
      if (!li.querySelector(':scope > ul, :scope > ol')) continue;
      const key = `toc:${id}:${branchPath(li)}`;
      li.classList.add('toc-branch');
      li.classList.toggle('folded', state.closed.includes(key));
      const fold = el('button', '', { type: 'button', className: 'toc-fold' });
      fold.setAttribute('aria-label', 'Fold');
      fold.append(icon('caret-down'));
      fold.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        const folded = li.classList.toggle('folded');
        state.closed = state.closed.filter((k) => k !== key);
        if (folded) state.closed.push(key);
        save();
      });
      li.prepend(fold);
    }
    tocTitles = new Set([...page.querySelectorAll('a[data-target]')].map((a) => a.dataset.target));
    body.replaceChildren(page);
    return true;
  }

  /** Draw what the panel shows now: what the box finds, or the view. */
  async function refresh() {
    const mine = ++ticket;
    try {
      tocs = await call('notes_panel_tocs');
      if (state.notesView !== ALL && !tocs.some((t) => t.id === state.notesView)) {
        state.notesView = ALL; // the table of contents is gone, or is no longer one
        save();
      }
      if (mine !== ticket) return;
      paintControls();
      const text = search.value.trim();
      if (state.notesView !== ALL) {
        if (!text || !tocTitles) {
          if (!(await showToc(state.notesView, mine))) return;
        }
        if (!text) return markCurrent();
      }
      if (text) {
        let hits = await call('notes_panel_search', { text });
        if (mine !== ticket) return;
        if (state.notesView !== ALL && tocTitles) hits = hits.filter((h) => tocTitles.has(h.title));
        if (!hits.length) return empty(`Nothing has “${text}”.`);
        list(hits.map(hitItem));
      } else {
        const notes = await call('notes_panel_list', { byTitle: state.notesByTitle, system: state.notesSystem });
        if (mine !== ticket) return;
        if (!notes.length) return empty('No notes yet.');
        list(notes.map(noteItem));
      }
      markCurrent();
    } catch (e) {
      if (mine === ticket) setMessage(String(e));
    }
  }

  function markCurrent() {
    const id = getCurrentId();
    for (const li of body.querySelectorAll('li.current')) li.classList.remove('current');
    if (!id) return;
    for (const a of body.querySelectorAll('a[data-id]')) if (a.dataset.id === id) a.closest('li')?.classList.add('current');
  }

  search.addEventListener('input', () => {
    clearTimeout(timer);
    timer = setTimeout(() => void refresh(), SEARCH_DELAY);
  });
  search.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && search.value) {
      e.stopPropagation(); // the first Esc empties the box; the next one is the page's
      search.value = '';
      void refresh();
    } else if (e.key === 'Enter') {
      body.querySelector('a[data-id], a[data-target]')?.click();
    }
  });
  view.addEventListener('change', () => {
    state.notesView = view.value;
    tocTitles = null;
    save();
    void refresh();
  });
  order.addEventListener('click', () => {
    state.notesByTitle = !state.notesByTitle;
    save();
    void refresh();
  });
  system.addEventListener('click', () => {
    state.notesSystem = !state.notesSystem;
    save();
    void refresh();
  });

  return {
    root,
    refresh: () => {
      tocTitles = null; // a table of contents is drawn again, as what it finds may have changed
      return refresh();
    },
    markCurrent,
    focusSearch: () => {
      search.focus();
      search.select();
    },
  };
}
