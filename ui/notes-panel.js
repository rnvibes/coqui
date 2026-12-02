// The sidebar's Notes panel with three tabs:
// - Notes: flat list of notes, title-filterable, sortable (modified, title, created), and groupable by any field.
// - Search: combo search over the vault (FTS + structured query conditions), saved searches, and selectable results
//   paired with the main-area batch / Inspect / Log workspace (`ui/search-workspace.js`).
// - Index: tag-hierarchy view where selecting a tag renders a collapsible recursive TOC based on tag hierarchy.

import { el, icon } from './dom.js';
import { contentTypes } from './content-types.js';
import { createSearchWorkspace } from './search-workspace.js';

export const TAB_NOTES = 'notes';
export const TAB_SEARCH = 'search';
export const TAB_INDEX = 'index';
const SEARCH_DELAY = 140;

/** `text` with the words a search found, which the backend puts between `\u2` and `\u3`, as `<mark>`s. */
export function marked(text) {
  const out = [];
  for (const [i, part] of text.split(/[\u0002\u0003]/).entries()) {
    if (!part) continue;
    out.push(i % 2 ? el('mark', part) : document.createTextNode(part));
  }
  return out;
}

/** What a locked note's title shows in a list: the bullets of a password field, as many whatever the title. */
export const LOCKED_MASK = '[●●●●●●]';

function noteLink(n) {
  const a = el('a', n.locked ? '' : n.label, { href: '#' });
  a.dataset.id = n.id;
  if (n.locked) {
    a.classList.add('locked-title');
    a.append(el('span', LOCKED_MASK, { className: 'locked-mask', ariaHidden: 'true' }), el('span', n.label, { className: 'locked-label' }));
  }
  return a;
}

function noteIconEl(n) {
  if (n.icon_src) return el('img', '', { className: 'note-icon', src: n.icon_src, alt: '' });
  return icon(n.icon || (n.media ? 'image' : 'note'));
}

function noteItem(n) {
  const li = el('li', '');
  li.append(noteIconEl(n), ' ', noteLink(n));
  if (n.system) li.classList.add('system');
  return li;
}

function splitComma(text) {
  return text.split(',').map((s) => s.trim()).filter(Boolean);
}

function emptyFilter() {
  return {
    text: '',
    tags: [],
    exclude_tags: [],
    untagged: false,
    title_mode: 'contains',
    title_text: '',
    field_name: '',
    field_op: 'has',
    field_value: '',
    content_type: '',
    linked_to: '',
    linked_from: '',
    include_system: false,
    sort: 'modified',
    desc: true,
    limit: 200,
  };
}

function hasActiveFilter(f) {
  return Boolean(
    f.text.trim()
    || f.tags.length > 0
    || f.exclude_tags.length > 0
    || f.untagged
    || f.title_text.trim()
    || f.field_name.trim()
    || f.content_type.trim()
    || f.linked_to.trim()
    || f.linked_from.trim()
  );
}

/**
 * The Notes sidebar panel with Notes, Search, and Index tabs.
 */
export function createNotesPanel({ call, state, save, getCurrentId, setMessage, showMain, onOpen, confirm }) {
  state.notesTab ??= TAB_NOTES;
  state.notesSort ??= state.notesByTitle ? 'title' : 'modified';
  state.notesDesc ??= state.notesSort !== 'title';
  state.notesGroupBy ??= '';
  state.notesSystem ??= false;
  state.notesIndexTag ??= '';

  const root = el('div', '', { className: 'notes-panel' });

  // ---- Top tab bar: Notes | Search | Index --------------------------------
  const tabBar = el('div', '', { className: 'notes-tabs', role: 'tablist' });
  const tabButtons = {};
  for (const [id, label] of [
    [TAB_NOTES, 'Notes'],
    [TAB_SEARCH, 'Search'],
    [TAB_INDEX, 'Index'],
  ]) {
    const btn = el('button', label, { type: 'button', className: 'notes-tab', role: 'tab' });
    btn.dataset.notesTab = id;
    btn.setAttribute('aria-selected', String(state.notesTab === id));
    btn.addEventListener('click', () => {
      if (state.notesTab === id) return;
      state.notesTab = id;
      save();
      paintTabs();
      void refresh();
    });
    tabButtons[id] = btn;
    tabBar.append(btn);
  }

  // ---- Shared metadata (fields & tags for dropdowns/autocomplete) ---------
  let allFields = [];
  let allTags = []; // [{ tag, count }]

  // ---- Workspace (main area for Search tab) -------------------------------
  const workspace = createSearchWorkspace({
    call,
    showMain,
    onOpen: (id) => {
      state.notesTab = TAB_NOTES;
      notesFilter.value = '';
      save();
      paintTabs();
      onOpen?.(id);
    },
    confirm,
    setMessage,
    onChanged: () => void refresh(),
  });

  // =========================================================================
  // TAB 1: NOTES (flat list, title-filterable, sortable, group-by field)
  // =========================================================================
  const notesPane = el('div', '', { className: 'notes-pane' });
  const notesFilter = el('input', '', { type: 'search', placeholder: 'Filter notes by title', className: 'notes-search', spellcheck: false });
  notesFilter.setAttribute('aria-label', 'Filter notes by title');

  const notesOptions = el('div', '', { className: 'notes-options' });
  const sortGroup = el('div', '', { className: 'notes-toggle-group', role: 'radiogroup', ariaLabel: 'Sort by' });
  const sortBtns = {};
  for (const [key, label] of [['modified', 'Modified'], ['title', 'Title'], ['created', 'Created']]) {
    const b = el('button', label, { type: 'button', className: 'notes-opt-btn', role: 'radio' });
    b.addEventListener('click', () => {
      if (state.notesSort === key) {
        state.notesDesc = !state.notesDesc;
      } else {
        state.notesSort = key;
        state.notesDesc = key !== 'title';
      }
      save();
      void refreshNotes();
    });
    sortBtns[key] = b;
    sortGroup.append(b);
  }
  const dirBtn = el('button', '', { type: 'button', className: 'notes-opt-icon', title: 'Toggle sort direction' });
  dirBtn.addEventListener('click', () => {
    state.notesDesc = !state.notesDesc;
    save();
    void refreshNotes();
  });

  const sysBtn = el('button', '', { type: 'button', className: 'notes-opt-icon' });
  sysBtn.append(icon('gear-six'));
  sysBtn.addEventListener('click', () => {
    state.notesSystem = !state.notesSystem;
    save();
    void refresh();
  });

  const notesOptRow1 = el('div', '', { className: 'notes-opt-row' });
  notesOptRow1.append(sortGroup, dirBtn, sysBtn);
  notesOptions.append(notesOptRow1);

  const notesSep = el('hr', '', { className: 'notes-sep' });
  const notesBody = el('div', '', { className: 'notes-list-aside notes-panel-body' });
  notesPane.append(notesFilter, notesOptions, notesSep, notesBody);

  let cachedNotes = [];

  function paintNotesControls() {
    for (const [key, b] of Object.entries(sortBtns)) {
      b.setAttribute('aria-checked', String(state.notesSort === key));
      b.classList.toggle('active', state.notesSort === key);
    }
    dirBtn.replaceChildren(icon(state.notesDesc ? 'sort-descending' : 'sort-ascending'));
    dirBtn.title = state.notesDesc ? 'Descending (click for ascending)' : 'Ascending (click for descending)';
    dirBtn.setAttribute('aria-label', dirBtn.title);

    sysBtn.title = state.notesSystem ? "Hide Coqui's own notes" : "Show Coqui's own notes";
    sysBtn.setAttribute('aria-label', sysBtn.title);
    sysBtn.setAttribute('aria-pressed', String(state.notesSystem));
  }

  function renderNotesList() {
    const q = notesFilter.value.trim().toLowerCase();
    const filtered = q ? cachedNotes.filter((n) => n.label.toLowerCase().includes(q) || n.title.toLowerCase().includes(q)) : cachedNotes;
    if (!filtered.length) {
      notesBody.replaceChildren(el('p', q ? `No notes match “${notesFilter.value.trim()}”.` : 'No notes yet.', { className: 'notes-empty' }));
      return;
    }
    const ul = el('ul', '');
    ul.append(...filtered.map(noteItem));
    notesBody.replaceChildren(ul);
    markCurrent();
  }

  notesFilter.addEventListener('input', renderNotesList);
  notesFilter.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && notesFilter.value) {
      e.stopPropagation();
      notesFilter.value = '';
      renderNotesList();
    } else if (e.key === 'Enter') {
      notesBody.querySelector('a[data-id]')?.click();
    }
  });

  // =========================================================================
  // TAB 2: SEARCH (Title search or Field key + fuzzy value search -> viewer table)
  // =========================================================================
  const searchPane = el('div', '', { className: 'notes-pane search-pane' });
  let searchTimer = null;

  const searchInput = el('input', '', { type: 'search', placeholder: 'Search title', className: 'notes-search', spellcheck: false });
  searchInput.setAttribute('aria-label', 'Search title');

  const searchSep = el('hr', '', { className: 'notes-sep' });

  // Field card: Key (rendered CAPS) with 3-keystroke IDE-style suggester
  const fieldCard = el('div', '', { className: 'search-card' });
  const fieldCardTitle = el('div', 'Field', { className: 'search-card-title' });
  const fieldCardBody = el('div', '', { className: 'search-card-body' });
  const fieldKeyLabel = el('label', 'Key', { className: 'search-card-label', htmlFor: 'search-field-key' });
  const fieldKeyWrap = el('div', '', { className: 'search-suggest-wrap' });
  const fieldKeyInput = el('input', '', {
    id: 'search-field-key',
    type: 'text',
    placeholder: 'Field key…',
    className: 'search-card-input',
    spellcheck: false,
    autocomplete: 'off',
  });
  fieldKeyInput.setAttribute('autocorrect', 'off');
  fieldKeyInput.setAttribute('autocapitalize', 'off');
  const fieldSuggest = el('ul', '', { className: 'search-suggest', role: 'listbox', hidden: true });
  fieldKeyWrap.append(fieldKeyInput, fieldSuggest);
  fieldCardBody.append(fieldKeyLabel, fieldKeyWrap);
  fieldCard.append(fieldCardTitle, fieldCardBody);

  searchPane.append(searchInput, searchSep, fieldCard);

  let suggestItems = [];
  let suggestIndex = 0;

  function fuzzyKeyMatch(haystack, needle) {
    let hi = 0;
    for (let ni = 0; ni < needle.length; ni++) {
      hi = haystack.indexOf(needle[ni], hi);
      if (hi === -1) return false;
      hi += 1;
    }
    return true;
  }

  function closeSuggest() {
    suggestItems = [];
    suggestIndex = 0;
    fieldSuggest.hidden = true;
    fieldSuggest.replaceChildren();
  }

  function acceptSuggest(value) {
    fieldKeyInput.value = value;
    closeSuggest();
    syncSearchPlaceholder();
    void runSearch();
  }

  function paintSuggest() {
    if (!suggestItems.length) {
      fieldSuggest.hidden = true;
      fieldSuggest.replaceChildren();
      return;
    }
    fieldSuggest.replaceChildren();
    suggestItems.forEach((name, idx) => {
      const li = el('li', name, {
        className: idx === suggestIndex ? 'search-suggest-item active' : 'search-suggest-item',
        role: 'option',
      });
      li.setAttribute('aria-selected', String(idx === suggestIndex));
      li.addEventListener('mousedown', (e) => {
        e.preventDefault();
        acceptSuggest(name);
      });
      fieldSuggest.append(li);
    });
    fieldSuggest.hidden = false;
  }

  function updateSuggest() {
    const q = fieldKeyInput.value.trim().toLowerCase();
    if (q.length < 3 || !allFields.length) {
      closeSuggest();
      return;
    }
    const prefix = [];
    const substr = [];
    const fuzzy = [];
    for (const f of allFields) {
      const fl = f.toLowerCase();
      if (fl === q) continue;
      if (fl.startsWith(q)) prefix.push(f);
      else if (fl.includes(q)) substr.push(f);
      else if (fuzzyKeyMatch(fl, q)) fuzzy.push(f);
    }
    suggestItems = [...prefix, ...substr, ...fuzzy].slice(0, 12);
    suggestIndex = 0;
    paintSuggest();
  }

  function syncSearchPlaceholder() {
    const key = fieldKeyInput.value.trim();
    const label = key ? `Search value of ${key}` : 'Search title';
    searchInput.placeholder = label;
    searchInput.setAttribute('aria-label', label);
  }

  function scheduleSearch() {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void runSearch(), SEARCH_DELAY);
  }

  searchInput.addEventListener('input', scheduleSearch);
  fieldKeyInput.addEventListener('input', () => {
    syncSearchPlaceholder();
    updateSuggest();
    scheduleSearch();
  });
  fieldKeyInput.addEventListener('blur', closeSuggest);
  searchInput.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && searchInput.value) {
      e.stopPropagation();
      searchInput.value = '';
      void runSearch();
    }
  });
  fieldKeyInput.addEventListener('keydown', (e) => {
    if (!fieldSuggest.hidden && suggestItems.length) {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        suggestIndex = (suggestIndex + 1) % suggestItems.length;
        paintSuggest();
        return;
      }
      if (e.key === 'ArrowUp') {
        e.preventDefault();
        suggestIndex = (suggestIndex - 1 + suggestItems.length) % suggestItems.length;
        paintSuggest();
        return;
      }
      if (e.key === 'Enter' || e.key === 'Tab') {
        e.preventDefault();
        acceptSuggest(suggestItems[suggestIndex]);
        return;
      }
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        closeSuggest();
        return;
      }
    }
    if (e.key === 'Escape' && fieldKeyInput.value) {
      e.stopPropagation();
      fieldKeyInput.value = '';
      syncSearchPlaceholder();
      void runSearch();
    }
  });

  // =========================================================================
  // TAB 3: INDEX (tag hierarchy collapsible TOC)
  // =========================================================================
  const indexPane = el('div', '', { className: 'notes-pane index-pane' });
  const indexFilter = el('input', '', { type: 'search', placeholder: 'Filter tags…', className: 'notes-search', spellcheck: false });
  indexFilter.setAttribute('aria-label', 'Filter tags');

  const indexOptRow = el('div', '', { className: 'notes-opt-row' });
  const tagSelect = el('select', '', { className: 'notes-group-select', ariaLabel: 'Select root tag' });
  const indexSysBtn = el('button', '', { type: 'button', className: 'notes-opt-icon' });
  indexSysBtn.append(icon('gear-six'));
  indexSysBtn.addEventListener('click', () => {
    state.notesSystem = !state.notesSystem;
    save();
    void refresh();
  });
  indexOptRow.append(tagSelect, indexSysBtn);

  const indexSep = el('hr', '', { className: 'notes-sep' });
  const indexBody = el('div', '', { className: 'notes-list-aside notes-panel-body' });
  indexPane.append(indexFilter, indexOptRow, indexSep, indexBody);

  function paintIndexControls() {
    indexSysBtn.title = state.notesSystem ? "Hide Coqui's own notes" : "Show Coqui's own notes";
    indexSysBtn.setAttribute('aria-label', indexSysBtn.title);
    indexSysBtn.setAttribute('aria-pressed', String(state.notesSystem));

    const q = indexFilter.value.trim().toLowerCase();
    const visibleTags = q ? allTags.filter((t) => t.tag.toLowerCase().includes(q)) : allTags;
    tagSelect.replaceChildren(
      el('option', visibleTags.length ? 'Select a tag…' : 'No tags found', { value: '' }),
      ...visibleTags.map((t) => el('option', `${t.tag} (${t.count})`, { value: t.tag })),
    );
    if (state.notesIndexTag && visibleTags.some((t) => t.tag === state.notesIndexTag)) {
      tagSelect.value = state.notesIndexTag;
    } else if (state.notesIndexTag && !q && !allTags.some((t) => t.tag === state.notesIndexTag)) {
      state.notesIndexTag = '';
      save();
    }
  }

  function renderTagTree(nodes, rootTag, pathPrefix = '') {
    const ul = el('ul', '', { className: 'index-tree' });
    for (const node of nodes) {
      const li = el('li', '');
      if (node.system) li.classList.add('system');
      const path = pathPrefix ? `${pathPrefix}/${node.label}` : node.label;
      if (node.children && node.children.length > 0) {
        const key = `idx:${rootTag}:${path}`;
        li.classList.add('toc-branch');
        li.classList.toggle('folded', state.closed.includes(key));
        const fold = el('button', '', { type: 'button', className: 'toc-fold', ariaLabel: 'Fold' });
        fold.append(icon('caret-down'));
        fold.addEventListener('click', (e) => {
          e.preventDefault();
          e.stopPropagation();
          const folded = li.classList.toggle('folded');
          state.closed = state.closed.filter((k) => k !== key);
          if (folded) state.closed.push(key);
          save();
        });
        li.append(fold, noteIconEl(node), ' ', noteLink(node), renderTagTree(node.children, rootTag, path));
      } else {
        li.classList.add('toc-leaf');
        li.append(noteIconEl(node), ' ', noteLink(node));
      }
      ul.append(li);
    }
    return ul;
  }

  tagSelect.addEventListener('change', () => {
    state.notesIndexTag = tagSelect.value;
    save();
    void refreshIndex();
  });
  indexFilter.addEventListener('input', paintIndexControls);

  // ---- Tab switching & refresh orchestration ------------------------------
  root.append(tabBar, notesPane, searchPane, indexPane);

  function paintTabs() {
    for (const [id, btn] of Object.entries(tabButtons)) {
      btn.setAttribute('aria-selected', String(state.notesTab === id));
      btn.classList.toggle('active', state.notesTab === id);
    }
    notesPane.hidden = state.notesTab !== TAB_NOTES;
    searchPane.hidden = state.notesTab !== TAB_SEARCH;
    indexPane.hidden = state.notesTab !== TAB_INDEX;
  }

  let ticket = 0;

  async function refreshMeta() {
    const [fields, tags] = await Promise.all([
      call('notes_panel_fields').catch(() => []),
      call('notes_panel_tags', { system: state.notesSystem }).catch(() => []),
    ]);
    allFields = fields;
    allTags = tags;
  }

  async function refreshNotes(mine = ++ticket) {
    paintNotesControls();
    const notes = await call('notes_panel_list', {
      sort: state.notesSort,
      desc: state.notesDesc,
      system: state.notesSystem,
      groupBy: null,
    });
    if (mine !== ticket) return;
    cachedNotes = notes;
    renderNotesList();
  }

  async function runSearch(mine = ++ticket) {
    const text = searchInput.value.trim();
    const key = fieldKeyInput.value.trim();
    if (!text && !key) {
      workspace.clear();
      return;
    }
    const filter = key
      ? {
          ...emptyFilter(),
          field_name: key,
          field_op: text ? (text.includes('*') ? 'glob' : 'fuzzy') : 'has',
          field_value: text,
          include_system: state.notesSystem,
          sort: 'title',
          desc: false,
        }
      : {
          ...emptyFilter(),
          title_mode: text.includes('*') ? 'glob' : 'contains',
          title_text: text,
          include_system: state.notesSystem,
          sort: 'title',
          desc: false,
        };
    const results = await call('search_notes', { filter });
    if (mine !== ticket) return;
    workspace.show(results, { fieldKey: key || null });
  }

  async function refreshIndex(mine = ++ticket) {
    paintIndexControls();
    if (!state.notesIndexTag) {
      indexBody.replaceChildren(
        el('p', allTags.length ? 'Select a tag above to view its hierarchy.' : 'No tags in this vault yet.', { className: 'notes-empty' }),
      );
      return;
    }
    const tree = await call('notes_panel_tag_tree', { tag: state.notesIndexTag, system: state.notesSystem });
    if (mine !== ticket) return;
    if (!tree.length) {
      indexBody.replaceChildren(el('p', `No notes tagged “${state.notesIndexTag}”.`, { className: 'notes-empty' }));
      return;
    }
    indexBody.replaceChildren(renderTagTree(tree, state.notesIndexTag));
    markCurrent();
  }

  async function refresh() {
    const mine = ++ticket;
    paintTabs();
    try {
      await refreshMeta();
      if (mine !== ticket) return;
      if (state.notesTab === TAB_NOTES) {
        await refreshNotes(mine);
      } else if (state.notesTab === TAB_SEARCH) {
        syncSearchPlaceholder();
        await runSearch(mine);
      } else {
        await refreshIndex(mine);
      }
    } catch (e) {
      if (mine === ticket) setMessage?.(String(e));
    }
  }

  function markCurrent() {
    const id = getCurrentId();
    for (const li of root.querySelectorAll('li.current')) li.classList.remove('current');
    if (!id) return;
    for (const a of root.querySelectorAll('a[data-id]')) {
      if (a.dataset.id === id) {
        const li = a.closest('li');
        li?.classList.add('current');
        if (state.notesTab === TAB_NOTES && notesPane.contains(li)) {
          li?.scrollIntoView({ block: 'nearest' });
        }
      }
    }
  }

  paintTabs();
  return {
    root,
    refresh,
    markCurrent,
    focusSearch: () => {
      if (state.notesTab === TAB_SEARCH) {
        searchInput.focus();
        searchInput.select();
      } else if (state.notesTab === TAB_INDEX) {
        indexFilter.focus();
        indexFilter.select();
      } else {
        notesFilter.focus();
        notesFilter.select();
      }
    },
  };
}
