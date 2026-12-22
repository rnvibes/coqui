// The sidebar's Notes panel with three tabs:
// - Notes: title-filtered summaries, flat or projected by a literal title delimiter, with temporary child indexes.
// - Search: combo search over the vault (FTS + structured query conditions), saved searches, and selectable results
//   paired with the main-area batch / Inspect / Log workspace (`ui/search-workspace.js`).
// - Index: tag-hierarchy view where selecting a tag renders a collapsible recursive TOC based on tag hierarchy.

import { el, icon } from './dom.js';
import { markCurrent as markCurrentIn } from './mark-current.js';
import { contentTypes } from './content-types.js';
import { createSearchWorkspace } from './search-workspace.js';
import { PATTERN_MODES, groupsOf, refsOf, replacementProblem, colorInput, capturedSpans, jsPattern } from './pattern-groups.js';
import { projectTitles, TITLE_DELIMITERS } from './title-tree.js';

export const TAB_NOTES = 'notes';
export const TAB_SEARCH = 'search';
export const TAB_INDEX = 'index';
const SEARCH_DELAY = 140;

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
export function createNotesPanel({ call, state, save, getCurrentId, setMessage, showMain, closeMain, onCreate, onNewNote, onImportNote, onOpen, confirm, onDelimiter }) {
  state.notesTab ??= TAB_NOTES;
  state.notesSort ??= 'modified';
  state.notesDesc ??= state.notesSort !== 'title';
  state.notesSystem ??= false;
  state.notesIndexTag ??= '';
  state.notesSearchIn = state.notesSearchIn === 'content' ? 'content' : 'title';
  state.notesDelimiter = TITLE_DELIMITERS.includes(state.notesDelimiter) ? state.notesDelimiter : '';
  state.notesReplaceMode = PATTERN_MODES.some(([m]) => m === state.notesReplaceMode) ? state.notesReplaceMode : 'glob';
  state.closed ??= [];

  const root = el('div', '', { className: 'notes-panel' });

  // ---- Top tab bar: Notes | Search | Index --------------------------------
  const tabBar = el('div', '', { className: 'notes-tabs', role: 'tablist' });
  const tabButtons = {};

  // ---- Actions above the tabs: they do something, where the tabs change what is shown --------------------
  const actionBar = el('div', '', { className: 'notes-actions', role: 'toolbar', ariaLabel: 'Note actions' });
  function actionButton(name, label, run) {
    const b = el('button', '', { type: 'button', className: 'notes-opt-icon', title: label, ariaLabel: label });
    b.append(icon(name));
    b.addEventListener('click', run);
    actionBar.append(b);
    return b;
  }
  /** Fold or unfold every branch of the tree showing. */
  function foldAll(fold) {
    const shown = state.notesTab === TAB_INDEX ? indexPane : notesPane;
    const keys = [];
    for (const li of shown.querySelectorAll('li.toc-branch[data-fold-key]')) {
      li.classList.toggle('folded', fold);
      li.querySelector(':scope > .toc-fold')?.setAttribute('aria-expanded', String(!fold));
      keys.push(li.dataset.foldKey);
    }
    state.closed = state.closed.filter((k) => !keys.includes(k));
    if (fold) state.closed.push(...keys);
    save();
  }
  actionButton('plus', 'New note', () => onNewNote?.());
  actionButton('tray-arrow-down', 'Import note', () => onImportNote?.());
  actionButton('arrows-in-line-vertical', 'Collapse all', () => foldAll(true));
  actionButton('arrows-out-line-vertical', 'Expand all', () => foldAll(false));
  // the home note is the page the app lands on; the notion does not exist yet, so the button waits for it
  const homeBtn = actionButton('house', 'Home note (not set yet)', () => {});
  homeBtn.disabled = true;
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
      dismissIndex();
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
    onSelect: () => replaceCardSelectionChanged(),
  });

  // =========================================================================
  // TAB 1: NOTES (title filtering, ordering, and optional title hierarchy)
  // =========================================================================
  const notesPane = el('div', '', { className: 'notes-pane' });
  const notesFilter = el('input', '', { type: 'search', placeholder: 'Filter notes by title', className: 'notes-search', spellcheck: false });
  notesFilter.setAttribute('aria-label', 'Filter notes by title');

  const titleControls = el('div', '', { className: 'notes-opt-row notes-title-controls' });
  // Title: a toggle for each mark a title may be split at. Pressing one shows the titles as a tree split there; pressing it
  // again, the flat list. (Other ways to project the notes, by tag say, would be groups of their own beside this one.)
  const delimiterRow = el('fieldset', '', { className: 'notes-delimiters', title: 'Show titles as a tree, split at this mark' });
  delimiterRow.append(el('legend', 'Title'));
  const delimiterBtns = [];
  const paintDelimiters = () => {
    for (const b of delimiterBtns) b.setAttribute('aria-pressed', String(b.dataset.delimiter === state.notesDelimiter));
  };
  // the slashes together, then the rest
  for (const cluster of [['/', '\\'], ['-', ':']]) {
    const box = el('div', '', { className: 'notes-delimiter-cluster' });
    for (const d of cluster.filter((m) => TITLE_DELIMITERS.includes(m))) {
      const b = el('button', d, { type: 'button', className: 'notes-opt-btn notes-delimiter', title: `Split titles at ${d}`, ariaLabel: `Split titles at ${d}` });
      b.dataset.delimiter = d;
      b.addEventListener('click', () => {
        state.notesDelimiter = state.notesDelimiter === d ? '' : d;
        save();
        paintDelimiters();
        renderNotesList();
        onDelimiter?.(state.notesDelimiter);
      });
      delimiterBtns.push(b);
      box.append(b);
    }
    delimiterRow.append(box);
  }
  paintDelimiters();
  titleControls.append(notesFilter);
  const notesOptions = el('div', '', { className: 'notes-options' });
  const sortGroup = el('div', '', { className: 'notes-toggle-group', role: 'radiogroup', ariaLabel: 'Sort by' });
  const sortBtns = {};
  for (const [key, label] of [['modified', 'Modified'], ['title', 'Title'], ['created', 'Created']]) {
    const b = el('button', label, { type: 'button', className: 'notes-opt-btn', role: 'radio' });
    b.addEventListener('click', () => {
      if (state.notesSort === key) return; // the arrow beside them flips the direction
      state.notesSort = key;
      state.notesDesc = key !== 'title';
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
  notesPane.append(titleControls, delimiterRow, notesOptions, notesSep, notesBody);

  let cachedNotes = [];

  function paintNotesControls() {
    for (const [key, b] of Object.entries(sortBtns)) {
      b.setAttribute('aria-checked', String(state.notesSort === key));
      b.classList.toggle('active', state.notesSort === key);
    }
    dirBtn.replaceChildren(icon(state.notesDesc ? 'sort-descending' : 'sort-ascending'));
    dirBtn.title = state.notesDesc ? 'Descending (click for ascending)' : 'Ascending (click for descending)';
    dirBtn.setAttribute('aria-label', dirBtn.title);

    sysBtn.replaceChildren(icon(state.notesSystem ? 'eye' : 'eye-slash'));
    sysBtn.title = state.notesSystem ? "Hide Coqui's own notes" : "Show Coqui's own notes";
    sysBtn.setAttribute('aria-label', sysBtn.title);
    sysBtn.setAttribute('aria-pressed', String(state.notesSystem));
  }

  let projection = { roots: [], nodes: new Map() };
  let virtualKey = null;
  let virtualPage = null;

  function dismissIndex() {
    if (virtualPage?.isConnected) closeMain?.('title-index');
    virtualKey = null;
    virtualPage = null;
  }

  function openNode(node) {
    if (node.note) {
      virtualKey = null;
      virtualPage = null;
      onOpen?.(node.note.id);
    } else {
      virtualKey = node.key;
      drawIndex(node);
    }
  }

  function nodeLink(node) {
    const a = node.note ? noteLink({ ...node.note, label: state.notesDelimiter ? node.label : node.note.label }) : el('a', node.label, { href: '#' });
    a.dataset.prefix = node.key;
    a.title = node.note?.locked ? 'Locked note' : node.title;
    a.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      openNode(node);
    });
    return a;
  }

  function drawIndex(node) {
    const page = el('section', '', { className: 'title-index' });
    page.append(el('h1', node.title || '(empty title prefix)'));
    const create = el('button', 'Create note', { type: 'button', disabled: !node.title });
    create.addEventListener('click', () => onCreate?.(node.title));
    page.append(create);
    const list = el('ul');
    for (const child of node.children) {
      const li = el('li');
      li.append(nodeLink(child));
      list.append(li);
    }
    page.append(list);
    virtualPage = showMain?.(page, { kind: 'title-index', title: node.title, keepFocus: true });
  }

  function renderTitleTree(nodes) {
    // the flat list is drawn with the same rows as a hierarchy (`title-list` for `title-tree`), so that nothing moves when a
    // delimiter is chosen or taken away
    const ul = el('ul', '', { className: state.notesDelimiter ? 'index-tree title-tree' : 'index-tree title-list' });
    for (const node of nodes) {
      const li = el('li');
      const a = nodeLink(node);
      if (node.note?.system) li.classList.add('system');
      if (node.children.length) {
        const key = `title:${state.notesDelimiter}:${node.key}`;
        const folded = state.closed.includes(key);
        li.classList.add('toc-branch');
        li.dataset.foldKey = key;
        li.classList.toggle('folded', folded);
        const fold = el('button', '', { type: 'button', className: 'toc-fold' });
        fold.dataset.prefix = node.key;
        fold.setAttribute('aria-label', `Expand or collapse ${node.note?.locked ? 'locked note' : node.label}`);
        fold.setAttribute('aria-expanded', String(!folded));
        fold.append(icon('caret-down'));
        fold.addEventListener('click', (e) => {
          e.preventDefault();
          e.stopPropagation();
          const closed = li.classList.toggle('folded');
          fold.setAttribute('aria-expanded', String(!closed));
          state.closed = state.closed.filter((k) => k !== key);
          if (closed) state.closed.push(key);
          save();
        });
        li.append(fold, node.note ? noteIconEl(node.note) : icon('folder'), ' ', a, renderTitleTree(node.children));
      } else {
        li.classList.add('toc-leaf');
        li.append(node.note ? noteIconEl(node.note) : icon('folder'), ' ', a);
      }
      ul.append(li);
    }
    return ul;
  }

  /** Forget the folds under `prefix` that name a place that is gone: `valid` says which still are. Kept lists would only grow. */
  function pruneClosed(prefix, valid) {
    const kept = state.closed.filter((k) => !k.startsWith(prefix) || valid(k.slice(prefix.length)));
    if (kept.length === state.closed.length) return;
    state.closed = kept;
    save();
  }

  function renderNotesList() {
    const focused = notesBody.contains(document.activeElement) ? document.activeElement : null;
    const q = notesFilter.value.trim();
    projection = projectTitles(cachedNotes, { query: q, delimiter: state.notesDelimiter, sort: state.notesSort, desc: state.notesDesc });
    // with every note listed, a fold of a title that no note has any more is let go
    if (!q && state.notesDelimiter) pruneClosed(`title:${state.notesDelimiter}:`, (key) => projection.nodes.has(key));
    if (!projection.roots.length) {
      notesBody.replaceChildren(el('p', q ? `No notes match “${q}”.` : 'No notes yet.', { className: 'notes-empty' }));
    } else {
      notesBody.replaceChildren(renderTitleTree(projection.roots));
    }
    if (focused?.dataset.prefix) [...notesBody.querySelectorAll('[data-prefix]')].find((a) => a.dataset.prefix === focused.dataset.prefix && a.tagName === focused.tagName)?.focus();
    markCurrent();
    if (virtualKey && virtualPage?.isConnected) {
      const node = projection.nodes.get(virtualKey);
      if (!state.notesDelimiter || !node) dismissIndex();
      else if (node.note) openNode(node);
      else drawIndex(node);
    } else {
      virtualKey = null;
      virtualPage = null;
    }
  }

  // Arrows (and j k h l) walk a tree of links, Right and Left open and close its branches; `links` says which are its links
  function wireTreeKeys(body, links) {
    body.addEventListener('keydown', (e) => {
      const a = e.target.closest(links);
      if (!a || e.metaKey || e.ctrlKey || e.altKey) return;
      const shown = [...body.querySelectorAll(links)].filter((n) => n.getClientRects().length);
      const at = shown.indexOf(a);
      const li = a.closest('li');
      const fold = li.querySelector(':scope > .toc-fold');
      if (['ArrowDown', 'j'].includes(e.key)) shown[Math.min(at + 1, shown.length - 1)]?.focus();
      else if (['ArrowUp', 'k'].includes(e.key)) shown[Math.max(at - 1, 0)]?.focus();
      else if (e.key === 'Home') shown[0]?.focus();
      else if (e.key === 'End') shown.at(-1)?.focus();
      else if (['ArrowRight', 'l'].includes(e.key)) {
        if (fold && li.classList.contains('folded')) fold.click();
        else li.querySelector(`:scope > ul ${links}`)?.focus();
      } else if (['ArrowLeft', 'h'].includes(e.key)) {
        if (fold && !li.classList.contains('folded')) fold.click();
        else li.parentElement.closest('li')?.querySelector(`:scope > ${links}`)?.focus();
      } else return;
      e.preventDefault();
      e.stopPropagation();
    });
  }
  wireTreeKeys(notesBody, 'a[data-prefix]');

  notesFilter.addEventListener('input', renderNotesList);
  notesFilter.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && notesFilter.value) {
      e.stopPropagation();
      notesFilter.value = '';
      renderNotesList();
    } else if (e.key === 'Enter') {
      notesBody.querySelector('a[data-prefix]')?.click();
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

  // where the words typed are looked for: in the titles, or in what the notes say (with the words found shown under each)
  const scopeSelect = el('select', '', { className: 'notes-group-select' });
  scopeSelect.setAttribute('aria-label', 'Search in');
  scopeSelect.append(el('option', 'Titles', { value: 'title' }), el('option', 'Text', { value: 'content' }));
  scopeSelect.value = state.notesSearchIn;
  const searchRow = el('div', '', { className: 'notes-opt-row notes-title-controls' });
  // the groups of what is searched for, in color: `*` and `?` in a glob, `( )` in a regex (see pattern-groups.js)
  const searchColored = colorInput(searchInput, () =>
    groupsOf(state.notesReplaceMode, searchInput.value).map((g) => ({ start: g.start, end: g.end, index: g.index })));
  searchRow.append(scopeSelect, searchColored.el);
  scopeSelect.addEventListener('change', () => {
    state.notesSearchIn = scopeSelect.value;
    save();
    syncSearchPlaceholder();
    void runSearch();
  });

  searchPane.append(searchRow, searchSep, fieldCard);

  // ---- Replace card: the text searched for, read as a pattern, replaced in the notes selected in the table ----------
  const replaceCard = el('div', '', { className: 'search-card replace-card' });
  const replaceBody = el('div', '', { className: 'search-card-body' });
  const modeSelect = el('select', '', { className: 'notes-group-select', id: 'replace-mode' });
  modeSelect.setAttribute('aria-label', 'Read the search text as');
  modeSelect.title = 'How the search text is read: Glob (* and ? are groups), Regex (its own groups), or Plain (as it is)';
  for (const [value, label] of PATTERN_MODES) modeSelect.append(el('option', label, { value }));
  modeSelect.value = state.notesReplaceMode;
  const replaceInput = el('input', '', { type: 'text', placeholder: 'Replace with…', className: 'search-card-input', id: 'replace-with', spellcheck: false, autocomplete: 'off' });
  replaceInput.setAttribute('autocorrect', 'off');
  replaceInput.setAttribute('autocapitalize', 'off');
  const replaceColored = colorInput(replaceInput, () => {
    const groups = groupsOf(state.notesReplaceMode, searchInput.value);
    return refsOf(state.notesReplaceMode, replaceInput.value, groups).map((r) => ({ start: r.start, end: r.end, index: r.group?.index ?? 0, bad: !r.group && r.ref !== '0' }));
  });
  const replaceScope = el('select', '', { className: 'notes-group-select' });
  replaceScope.setAttribute('aria-label', 'Replace in');
  const caseBox = el('input', '', { type: 'checkbox', id: 'replace-case' });
  const wordBox = el('input', '', { type: 'checkbox', id: 'replace-word' });
  const checks = el('div', '', { className: 'replace-checks' });
  checks.append(el('label', '', { htmlFor: 'replace-case' }), el('label', '', { htmlFor: 'replace-word' }));
  checks.children[0].append(caseBox, ' Match case');
  checks.children[1].append(wordBox, ' Whole word');
  const previewBtn = el('button', 'Preview', { type: 'button', className: 'batch-btn' });
  const applyBtn = el('button', 'Replace', { type: 'button', className: 'batch-btn batch-btn-primary', disabled: true });
  const replaceActions = el('div', '', { className: 'replace-actions' });
  replaceActions.append(previewBtn, applyBtn);
  const replaceHint = el('div', '', { className: 'replace-hint', role: 'status' });
  const replacePreview = el('div', '', { className: 'replace-preview' });
  replaceBody.append(
    el('label', 'Read as', { className: 'search-card-label', htmlFor: 'replace-mode' }), modeSelect,
    el('label', 'With', { className: 'search-card-label', htmlFor: 'replace-with' }), replaceColored.el,
    el('label', 'In', { className: 'search-card-label' }), replaceScope,
  );
  replaceCard.append(el('div', 'Replace', { className: 'search-card-title' }), replaceBody, checks, replaceActions, replaceHint, replacePreview);

  let previewed = null; // { ids, op } of the preview on show: what Replace does
  const MODE_HINT = {
    glob: 'Each * or ? is a group: $1 is what the first one matched.',
    regex: 'Each ( ) is a group: $1, or ${name} for (?<name>…). Write ${1}x before a letter, $$ for a dollar.',
    plain: 'The text as it is. No groups.',
  };

  function syncReplaceScope() {
    const key = fieldKeyInput.value.trim();
    const kept = replaceScope.value;
    replaceScope.replaceChildren(
      el('option', 'Titles', { value: 'title' }),
      el('option', 'Text', { value: 'content' }),
      el('option', 'Tags', { value: 'tags' }),
      ...(key ? [el('option', `Field ${key}`, { value: 'field' })] : [el('option', 'All fields', { value: 'all_fields' })]),
      el('option', 'Everything', { value: 'all' }),
    );
    const want = key ? 'field' : scopeSelect.value;
    replaceScope.value = [...replaceScope.options].some((o) => o.value === kept) && replaceScope.dataset.touched ? kept : want;
  }
  replaceScope.addEventListener('change', () => {
    replaceScope.dataset.touched = '1';
    staleReplace();
  });

  function replaceProblems() {
    const mode = state.notesReplaceMode;
    return replacementProblem(mode, replaceInput.value, groupsOf(mode, searchInput.value));
  }

  /** What is typed changed: the colors are drawn again, and a preview on show no longer says what Replace would do. */
  function staleReplace() {
    searchColored.paint();
    replaceColored.paint();
    previewed = null;
    applyBtn.disabled = true;
    replacePreview.replaceChildren();
    const problem = replaceProblems();
    replaceInput.classList.toggle('pg-invalid', Boolean(problem));
    replaceHint.textContent = problem || MODE_HINT[state.notesReplaceMode];
    replaceHint.classList.toggle('bad', Boolean(problem));
    previewBtn.disabled = Boolean(problem) || !searchInput.value.trim();
  }
  function replaceCardSelectionChanged() {
    previewed = null;
    applyBtn.disabled = true;
  }

  function replaceOp() {
    const scope = replaceScope.value;
    return {
      kind: 'search_replace',
      find: searchInput.value.trim(),
      replace: replaceInput.value,
      scope,
      field: scope === 'field' ? fieldKeyInput.value.trim() : null,
      case_sensitive: caseBox.checked,
      whole_word: wordBox.checked,
      mode: state.notesReplaceMode,
    };
  }

  previewBtn.addEventListener('click', async () => {
    const ids = workspace.selected();
    replacePreview.replaceChildren();
    previewed = null;
    applyBtn.disabled = true;
    if (!ids.length) {
      replaceHint.textContent = 'Select the notes to change in the table first.';
      replaceHint.classList.add('bad');
      return;
    }
    const op = replaceOp();
    try {
      const p = await call('batch_preview', { noteIds: ids, op });
      const re = jsPattern(op.mode, op.find, { caseSensitive: op.case_sensitive });
      replaceHint.classList.toggle('bad', p.errors > 0);
      replaceHint.textContent = `${p.affected} to change · ${p.skipped} unchanged${p.errors ? ` · ${p.errors} problem${p.errors === 1 ? '' : 's'}: nothing is changed until they are fixed` : ''}`;
      for (const it of p.items.filter((i) => i.status !== 'skip').slice(0, 200)) {
        const row = el('div', '', { className: `replace-row ${it.status}` });
        const before = el('div', '', { className: 'replace-before' });
        before.append(...(it.before ? capturedSpans(op.scope === 'title' || op.scope === 'tags' ? re : null, it.before) : [el('span', it.title)]));
        row.append(before);
        if (it.after) row.append(el('div', it.after, { className: 'replace-after' }));
        if (it.status === 'error') row.append(el('div', it.detail, { className: 'replace-detail' }));
        replacePreview.append(row);
      }
      previewed = { ids, op };
      applyBtn.disabled = p.affected === 0 || p.errors > 0;
    } catch (e) {
      replaceHint.textContent = String(e);
      replaceHint.classList.add('bad');
    }
  });

  applyBtn.addEventListener('click', async () => {
    if (!previewed) return;
    const { ids, op } = previewed;
    const ok = confirm ? await confirm('Replace', `Change ${ids.length} selected note${ids.length === 1 ? '' : 's'} where “${op.find}” is found?`, 'Replace') : false;
    if (!ok) return;
    try {
      const r = await call('batch_apply', { noteIds: ids, op, log: false });
      previewed = null;
      applyBtn.disabled = true;
      replacePreview.replaceChildren();
      replaceHint.classList.remove('bad');
      replaceHint.textContent = `Changed ${r.applied} note${r.applied === 1 ? '' : 's'}.`;
      void runSearch();
      void refresh();
    } catch (e) {
      replaceHint.textContent = String(e);
      replaceHint.classList.add('bad');
    }
  });

  modeSelect.addEventListener('change', () => {
    state.notesReplaceMode = modeSelect.value;
    save();
    staleReplace();
    scheduleSearch();
  });
  for (const input of [searchInput, replaceInput, fieldKeyInput]) input.addEventListener('input', () => { syncReplaceScope(); staleReplace(); });
  for (const box of [caseBox, wordBox]) box.addEventListener('change', staleReplace);
  scopeSelect.addEventListener('change', () => { syncReplaceScope(); staleReplace(); });
  syncReplaceScope();
  staleReplace();

  searchPane.append(replaceCard);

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
    const label = key ? `Search value of ${key}` : scopeSelect.value === 'content' ? 'Search text' : 'Search title';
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
  indexSysBtn.addEventListener('click', () => {
    state.notesSystem = !state.notesSystem;
    save();
    void refresh();
  });
  indexOptRow.append(tagSelect, indexSysBtn);

  const indexSep = el('hr', '', { className: 'notes-sep' });
  const indexBody = el('div', '', { className: 'notes-list-aside notes-panel-body' });
  indexPane.append(indexFilter, indexOptRow, indexSep, indexBody);
  wireTreeKeys(indexBody, 'a[data-id]');

  function paintIndexControls() {
    indexSysBtn.replaceChildren(icon(state.notesSystem ? 'eye' : 'eye-slash'));
    indexSysBtn.title = state.notesSystem ? "Hide Coqui's own notes" : "Show Coqui's own notes";
    indexSysBtn.setAttribute('aria-label', indexSysBtn.title);
    indexSysBtn.setAttribute('aria-pressed', String(state.notesSystem));

    const q = indexFilter.value.trim().toLowerCase();
    // the tag whose tree is shown stays on the list, whatever the filter says, so that the select says what is below it
    const visibleTags = q ? allTags.filter((t) => t.tag.toLowerCase().includes(q) || t.tag === state.notesIndexTag) : allTags;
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
        li.dataset.foldKey = key;
        li.classList.toggle('folded', state.closed.includes(key));
        const folded0 = li.classList.contains('folded');
        const fold = el('button', '', { type: 'button', className: 'toc-fold' });
        fold.setAttribute('aria-label', `Expand or collapse ${node.locked ? 'locked note' : node.label}`);
        fold.setAttribute('aria-expanded', String(!folded0));
        fold.append(icon('caret-down'));
        fold.addEventListener('click', (e) => {
          e.preventDefault();
          e.stopPropagation();
          const folded = li.classList.toggle('folded');
          fold.setAttribute('aria-expanded', String(!folded));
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
  root.append(actionBar, tabBar, notesPane, searchPane, indexPane);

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

  // Only the tab being shown asks for what it needs: the field names are for the Search tab's suggester, the tags for the
  // Index tab's select. The Notes tab, drawn after every save, needs neither.
  async function refreshMeta() {
    if (state.notesTab === TAB_SEARCH) allFields = await call('notes_panel_fields').catch(() => []);
    else if (state.notesTab === TAB_INDEX) allTags = await call('notes_panel_tags', { system: state.notesSystem }).catch(() => []);
  }

  // Each tab's draw is asked for by controls of its own (a sort button, the search box, the tag select) as well as by
  // `refresh`: a failure of any of them is said in the message line, never left as an error nobody sees. A draw that has been
  // overtaken by a newer one says nothing.
  const guarded = (draw) => async (mine = ++ticket) => {
    try {
      await draw(mine);
    } catch (e) {
      if (mine === ticket) setMessage?.(String(e));
    }
  };

  const refreshNotes = guarded(async (mine) => {
    paintNotesControls();
    const notes = await call('notes_panel_list', {
      sort: state.notesSort,
      desc: state.notesDesc,
      system: state.notesSystem,
    });
    if (mine !== ticket) return;
    cachedNotes = notes;
    renderNotesList();
  });

  const runSearch = guarded(async (mine) => {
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
      : scopeSelect.value === 'content'
        ? {
            ...emptyFilter(),
            text,
            regex: state.notesReplaceMode === 'regex',
            scopes: ['content'],
            include_system: state.notesSystem,
            sort: '', // best match first
            desc: false,
          }
        : {
            ...emptyFilter(),
            ...(state.notesReplaceMode === 'regex'
              ? { text, regex: true, scopes: ['title'], title_mode: '' }
              : { title_mode: text.includes('*') && state.notesReplaceMode === 'glob' ? 'glob' : 'contains', title_text: text }),
            include_system: state.notesSystem,
            sort: 'title',
            desc: false,
          };
    const results = await call('search_notes', { filter });
    if (mine !== ticket) return;
    workspace.show(results, { fieldKey: key || null, ranked: !key && scopeSelect.value === 'content' });
  });

  const refreshIndex = guarded(async (mine) => {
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
    const places = new Set();
    const walk = (nodes, prefix) => nodes.forEach((n) => {
      const path = prefix ? `${prefix}/${n.label}` : n.label;
      places.add(path);
      walk(n.children ?? [], path);
    });
    walk(tree, '');
    pruneClosed(`idx:${state.notesIndexTag}:`, (path) => places.has(path));
    indexBody.replaceChildren(renderTagTree(tree, state.notesIndexTag));
    markCurrent();
  });

  // A save, a vault event and the view coming back each ask for a refresh, often together. One in flight is let finish, and
  // those that ask meanwhile share a single one after it, so a burst costs two reads of the vault, not one for each.
  let running = null;
  let again = false;
  function refresh() {
    if (running) {
      again = true;
      return running;
    }
    running = (async () => {
      do {
        again = false;
        await refreshNow();
      } while (again);
    })().finally(() => { running = null; });
    return running;
  }

  async function refreshNow() {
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
    const [first] = markCurrentIn(root, getCurrentId()).filter((li) => notesPane.contains(li));
    if (state.notesTab === TAB_NOTES) first?.scrollIntoView({ block: 'nearest' });
  }

  paintTabs();
  return {
    root,
    refresh,
    markCurrent,
    /** The Index, on `tag`. */
    showTag: async (tag) => {
      dismissIndex();
      state.notesTab = TAB_INDEX;
      state.notesIndexTag = tag;
      save();
      paintTabs();
      await refresh();
    },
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
