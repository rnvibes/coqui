// Main-area selectable, sortable table of search results with batch delete.

import { el } from './dom.js';

/** `text` with the words a search found, which the backend puts between `\u2` and `\u3`, as `<mark>`s. */
function marked(text) {
  const out = [];
  for (const [i, part] of text.split(/[\u0002\u0003]/).entries()) {
    if (!part) continue;
    out.push(i % 2 ? el('mark', part) : document.createTextNode(part));
  }
  return out;
}

function formatDate(iso) {
  if (!iso) return '';
  return iso.slice(0, 10);
}

/**
 * Main-area table for Search results.
 * Shows nothing until `show(results)` is called with an active search.
 */
export function createSearchWorkspace({ call, showMain, onOpen, onChanged, onSelect, confirm, setMessage }) {
  let rows = [];
  let fieldKey = null;
  const selectedIds = new Set();
  let sortCol = 'title';
  let sortDesc = false;
  // a search of the text comes in the order of how well each note answers it: kept in `rank`, and a way to sort by
  let ranked = false;
  let pageEl = null;

  function isOpen() {
    return Boolean(pageEl && pageEl.isConnected);
  }

  function sortedRows() {
    const copy = [...rows];
    const dir = sortDesc ? -1 : 1;
    copy.sort((a, b) => {
      let av = '';
      let bv = '';
      if (sortCol === 'relevance') {
        av = a.rank;
        bv = b.rank;
      } else if (sortCol === 'title') {
        av = (a.label || '').toLowerCase();
        bv = (b.label || '').toLowerCase();
      } else if (sortCol === 'field') {
        av = (a.field_value || '').toLowerCase();
        bv = (b.field_value || '').toLowerCase();
      } else if (sortCol === 'tags') {
        av = (a.tags || []).join(', ').toLowerCase();
        bv = (b.tags || []).join(', ').toLowerCase();
      } else if (sortCol === 'created') {
        av = a.created || '';
        bv = b.created || '';
      } else {
        av = a.modified || '';
        bv = b.modified || '';
      }
      if (av < bv) return -1 * dir;
      if (av > bv) return 1 * dir;
      return 0;
    });
    return copy;
  }

  function render() {
    onSelect?.(selectedIds.size);
    if (!pageEl) return;
    pageEl.replaceChildren();

    const bar = el('div', '', { className: 'search-table-bar' });
    const count = el('span', `${rows.length} match${rows.length === 1 ? '' : 'es'} · ${selectedIds.size} selected`, { className: 'search-table-count' });
    const allBtn = el('button', 'All', { type: 'button', className: 'batch-btn', disabled: rows.length === 0 });
    const noneBtn = el('button', 'None', { type: 'button', className: 'batch-btn', disabled: selectedIds.size === 0 });
    const invBtn = el('button', 'Invert', { type: 'button', className: 'batch-btn', disabled: rows.length === 0 });
    const delBtn = el('button', selectedIds.size ? `Delete (${selectedIds.size})` : 'Delete', {
      type: 'button',
      className: 'batch-btn batch-btn-danger',
      disabled: selectedIds.size === 0,
    });

    allBtn.addEventListener('click', () => {
      for (const r of rows) selectedIds.add(r.id);
      render();
    });
    noneBtn.addEventListener('click', () => {
      selectedIds.clear();
      render();
    });
    invBtn.addEventListener('click', () => {
      for (const r of rows) {
        if (selectedIds.has(r.id)) selectedIds.delete(r.id);
        else selectedIds.add(r.id);
      }
      render();
    });
    delBtn.addEventListener('click', async () => {
      const ids = [...selectedIds];
      if (!ids.length) return;
      const ok = confirm
        ? await confirm('Delete notes', `Permanently delete ${ids.length} selected note${ids.length === 1 ? '' : 's'}? This cannot be undone.`, 'Delete')
        : false;
      if (!ok) return;
      try {
        await call('batch_apply', { noteIds: ids, op: { kind: 'bulk_delete' }, log: false });
        selectedIds.clear();
        onChanged?.();
      } catch (e) {
        setMessage?.(String(e));
      }
    });

    bar.append(count, allBtn, noneBtn, invBtn, delBtn);
    pageEl.append(bar);

    if (!rows.length) {
      pageEl.append(el('p', 'No matching notes.', { className: 'batch-empty' }));
      return;
    }

    const table = el('table', '', { className: 'search-results-table' });
    const thead = el('thead');
    const hrow = el('tr');

    const checkAllCell = el('th', '', { className: 'search-col-check' });
    const checkAll = el('input', '', {
      type: 'checkbox',
      checked: rows.length > 0 && selectedIds.size === rows.length,
      indeterminate: selectedIds.size > 0 && selectedIds.size < rows.length,
    });
    checkAll.setAttribute('aria-label', 'Select all');
    checkAll.addEventListener('change', () => {
      if (checkAll.checked) {
        for (const r of rows) selectedIds.add(r.id);
      } else {
        selectedIds.clear();
      }
      render();
    });
    checkAllCell.append(checkAll);
    hrow.append(checkAllCell);

    const cols = [
      ...(ranked ? [['relevance', 'Best match']] : []),
      ['title', 'Title'],
      ...(fieldKey ? [['field', fieldKey]] : []),
      ['tags', 'Tags'],
      ['modified', 'Modified'],
      ['created', 'Created'],
    ];
    for (const [col, label] of cols) {
      const th = el('th', '', { className: `search-col-${col}` });
      const btn = el('button', `${label}${sortCol === col ? (sortDesc ? ' ▾' : ' ▴') : ''}`, {
        type: 'button',
        className: 'search-sort-btn',
      });
      btn.addEventListener('click', () => {
        if (sortCol === col) sortDesc = !sortDesc;
        else {
          sortCol = col;
          sortDesc = col === 'modified' || col === 'created';
        }
        render();
      });
      th.append(btn);
      hrow.append(th);
    }
    thead.append(hrow);

    const tbody = el('tbody');
    for (const r of sortedRows()) {
      const tr = el('tr', '', { className: selectedIds.has(r.id) ? 'selected' : '' });
      const tdCheck = el('td', '', { className: 'search-col-check' });
      const cb = el('input', '', { type: 'checkbox', checked: selectedIds.has(r.id) });
      cb.setAttribute('aria-label', `Select ${r.label}`);
      cb.addEventListener('change', () => {
        if (cb.checked) selectedIds.add(r.id);
        else selectedIds.delete(r.id);
        render();
      });
      tdCheck.append(cb);

      const tdRank = el('td', String(r.rank + 1), { className: 'search-col-relevance' });
      const tdTitle = el('td', '', { className: 'search-col-title' });
      const a = el('a', r.locked ? '[●●●●●●]' : r.label, { href: '#' });
      a.addEventListener('click', (e) => {
        e.preventDefault();
        onOpen?.(r.id);
      });
      tdTitle.append(a);
      if (r.snippet) {
        // a search of the text of notes says where it found the words
        const found = el('div', '', { className: 'search-snippet' });
        found.append(...marked(r.snippet));
        tdTitle.append(found);
      }

      const tdTags = el('td', (r.tags || []).join(', '), { className: 'search-col-tags' });
      const tdMod = el('td', formatDate(r.modified), { className: 'search-col-modified' });
      const tdCre = el('td', formatDate(r.created), { className: 'search-col-created' });

      tr.append(tdCheck);
      if (ranked) tr.append(tdRank);
      tr.append(tdTitle);
      if (fieldKey) tr.append(el('td', r.field_value ?? '', { className: 'search-col-field' }));
      tr.append(tdTags, tdMod, tdCre);
      tbody.append(tr);
    }

    table.append(thead, tbody);
    pageEl.append(table);
  }

  function show(results, { fieldKey: nextFieldKey = null, ranked: nextRanked = false } = {}) {
    rows = (results ?? []).map((r, rank) => ({ ...r, rank }));
    fieldKey = nextFieldKey;
    if (!fieldKey && sortCol === 'field') sortCol = 'title';
    // a search of the text starts with the best match first; a choice made since is kept while the search goes on
    if (nextRanked && !ranked) {
      sortCol = 'relevance';
      sortDesc = false;
    } else if (!nextRanked && sortCol === 'relevance') sortCol = 'title';
    ranked = nextRanked;
    const valid = new Set(rows.map((r) => r.id));
    for (const id of [...selectedIds]) {
      if (!valid.has(id)) selectedIds.delete(id);
    }
    if (!isOpen()) {
      pageEl = el('div', '', { className: 'search-table-page' });
      showMain?.(pageEl, { kind: 'search', title: 'Search', keepFocus: true });
    }
    render();
  }

  function clear() {
    rows = [];
    fieldKey = null;
    ranked = false;
    if (sortCol === 'relevance') sortCol = 'title';
    selectedIds.clear();
    if (isOpen()) pageEl.replaceChildren();
  }

  return { show, clear, isOpen, selected: () => [...selectedIds] };
}
