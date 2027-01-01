// The top of the Library panel, where a reference is added: a dropzone that is also a button (a file dropped on it, or
// chosen when it is pressed, is scanned and its reference made, see `ensure_citation`; a .bib or .nbib file gives a
// reference for each of its entries, see `import_reference_file`), a button that does the same with the entries on the
// clipboard, as Cmd+V does while the panel is on show, and a form that makes a reference of no file from an entry typed
// in BibTeX's terms (see `new_reference`).

import { listen } from './bridge.js';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { citationFieldLabel } from './annotate.js';
import { el, icon } from './dom.js';

/** The files that can be sources: what the viewer scans for a reference. */
const SOURCE = /\.(pdf|epub)$/i;

/** The files that hold references written by another program. */
const ENTRIES = /\.(bib|nbib)$/i;

/** Text that is such a file's: a line that starts a BibTeX entry, or one of a PubMed record. The backend reads it; this
 *  only tells a paste that is the Library's from any other. */
const ENTRY_TEXT = /^\s*@[a-z]+\s*[{(]|^(PMID|OWN |STAT|TI {2}|BTI )- /im;

const ZONE_TEXT = 'Drop a PDF, EPUB, .bib or .nbib, or choose one';

// The window, not the page, is told of a file dropped on it (with the paths, which a page's own drop never has): the one
// dropzone shown takes it if it lands there.
let shown = null; // { root, zone, add(path), paste(text) }
let listening = false;

/** Whether a drop at `position` is the dropzone's, and so not for the page to import. */
export function libraryTakes(position) {
  if (!shown?.zone.isConnected || !position) return false;
  const box = shown.zone.getBoundingClientRect();
  const [x, y] = [position.x / devicePixelRatio, position.y / devicePixelRatio];
  return x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
}

function listenForDrops() {
  if (listening) return;
  listening = true;
  const hover = (on) => shown?.zone.classList.toggle('over', on);
  void listen('tauri://drag-over', (e) => hover(libraryTakes(e.payload?.position))).catch(() => {});
  void listen('tauri://drag-leave', () => hover(false)).catch(() => {});
  void listen('tauri://drag-drop', (e) => {
    hover(false);
    const path = e.payload?.paths?.[0];
    if (path && libraryTakes(e.payload.position)) shown.add(path);
  }).catch(() => {});
}

// Entries pasted while the panel is on show are the Library's, unless they are pasted into text being written elsewhere:
// then they are that text. One of the form's own boxes is no place for a whole entry, so there they are the Library's too.
function listenForPaste() {
  document.addEventListener('paste', (e) => {
    if (e.defaultPrevented || !shown?.root.isConnected || !shown.root.getClientRects().length || document.querySelector('dialog[open]')) return;
    const into = e.target instanceof Element ? e.target.closest('input, textarea, [contenteditable]') : null;
    if (into && !shown.root.contains(into)) return;
    const text = e.clipboardData?.getData('text/plain') ?? '';
    if (!ENTRY_TEXT.test(text)) return;
    e.preventDefault();
    shown.paste(text);
  });
}

/** What an import of several entries did, in a line; one that only made or found one reference shows it instead. */
function entriesSummary({ made, kept }) {
  const parts = [];
  if (made.length) parts.push(`added ${made.length}`);
  if (kept.length) parts.push(`${kept.length} already in the Library`);
  const text = parts.join(', ');
  return text && `${text[0].toUpperCase()}${text.slice(1)}.`;
}

/**
 * The dropzone and the form, built once and put back in the panel each time it is drawn, so what is typed survives a
 * redraw. `onOpen(id)` opens a note; `refresh()` draws the sidebar again.
 */
export function libraryAdd({ call, onOpen, refresh }) {
  const root = el('div', '', { className: 'library-add-body' });

  // a reference made or found is shown: the panel lists it, and its note is opened
  const show = async (title) => {
    await refresh();
    const made = await call('open_note', { title });
    onOpen(made.id);
  };

  // the dropzone
  const zone = el('button', '', { type: 'button', className: 'library-drop', title: 'Drop a file here, or press to choose one' });
  const zoneText = el('span', ZONE_TEXT);
  zone.append(icon('file-arrow-down'), zoneText);
  const pasteButton = el('button', '', { type: 'button', className: 'side-btn library-paste', title: 'Add the references on the clipboard (Cmd+V does the same here)' });
  pasteButton.append(icon('clipboard-text'), el('span', 'Paste BibTeX or .nbib'));
  const zoneSaid = el('p', '', { role: 'status', className: 'library-said' });
  const zoneErr = el('p', '', { role: 'alert', className: 'library-error' });
  let adding = false;
  /** Do `work` with the dropzone saying `doing`; what goes wrong is said under it. One at a time. */
  const working = async (doing, work) => {
    if (adding) return;
    zoneErr.textContent = zoneSaid.textContent = '';
    adding = true;
    zone.classList.add('working');
    zoneText.textContent = doing;
    try {
      await work();
    } catch (e) {
      zoneErr.textContent = String(e);
    } finally {
      adding = false;
      zone.classList.remove('working');
      zoneText.textContent = ZONE_TEXT;
    }
  };
  const showEntries = async (done) => {
    zoneErr.textContent = done.errors.join('\n');
    const all = [...done.made, ...done.kept];
    if (all.length === 1) return show(all[0]);
    zoneSaid.textContent = entriesSummary(done);
    if (done.made.length) await refresh();
  };
  const add = (path) => {
    const doing = `Reading ${path.split('/').pop()}…`;
    if (ENTRIES.test(path)) return working(doing, async () => showEntries(await call('import_reference_file', { path })));
    // a file that has a reference already has it opened
    if (SOURCE.test(path)) return working(doing, async () => show((await call('ensure_citation', { path })).title));
    zoneSaid.textContent = '';
    zoneErr.textContent = 'Only a PDF, an EPUB, a .bib or a .nbib can be added here.';
  };
  const paste = (text) => working('Reading what was pasted…', async () => showEntries(await call('import_references', { text })));
  pasteButton.addEventListener('click', async () => {
    let text;
    try {
      text = await call('clipboard_text');
    } catch (e) {
      return void (zoneErr.textContent = String(e));
    }
    if (text?.trim()) return void paste(text);
    zoneSaid.textContent = '';
    zoneErr.textContent = 'There is no text on the clipboard.';
  });
  zone.addEventListener('click', async () => {
    let path;
    try {
      path = await openDialog({ title: 'Add to the Library', multiple: false, filters: [{ name: 'PDF, EPUB, BibTeX or nbib', extensions: ['pdf', 'epub', 'bib', 'nbib'] }] });
    } catch (e) {
      return void (zoneErr.textContent = String(e));
    }
    if (typeof path === 'string') void add(path);
  });
  if (!shown) listenForPaste();
  shown = { root, zone, add, paste };
  listenForDrops();

  // the form: the entry type, then the fields that type asks for (as the backend lists them, see `field_order`), then
  // any others typed; a change of type lays it out again and keeps what was typed
  const form = el('form', '', { className: 'library-form' });
  const typeSelect = el('select', '', { name: 'entrytype', id: 'library-entrytype' });
  // laid out as the editor lays out a note's fields: a name, then its value, row under row
  const grid = el('div', '', { className: 'library-fields' });
  const err = el('p', '', { role: 'alert', className: 'library-error' });
  const save = el('button', 'Add reference', { type: 'submit', className: 'library-save' });
  let orders = {};
  let values = {};
  const nameCell = (text, id) => el('label', `${text}:`, { className: 'field-name', htmlFor: id });
  const paint = () => {
    const order = orders[typeSelect.value] ?? [];
    const names = [...order, ...Object.keys(values).filter((n) => values[n] && !order.includes(n))];
    grid.replaceChildren(nameCell('Type', typeSelect.id), typeSelect);
    for (const name of names) {
      const id = `library-field-${name}`;
      const input = el('input', '', { type: 'text', name, id, value: values[name] ?? '', autocomplete: 'off', className: 'field-value' });
      input.addEventListener('input', () => {
        values[name] = input.value;
      });
      grid.append(nameCell(citationFieldLabel(name), id), input);
    }
  };
  typeSelect.addEventListener('change', paint);
  form.append(el('div', 'New reference', { className: 'side-title' }), grid, err, save);
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    err.textContent = '';
    save.disabled = true;
    try {
      const cite = await call('new_reference', { entryType: typeSelect.value, fields: { ...values } });
      values = {};
      paint();
      await show(cite.title);
    } catch (ex) {
      err.textContent = String(ex);
    } finally {
      save.disabled = false;
    }
  });
  call('entry_types')
    .then((types) => {
      orders = types.orders ?? {};
      for (const t of types.types ?? []) typeSelect.append(el('option', t, { value: t, selected: t === 'book' }));
      paint();
    })
    .catch((e) => {
      err.textContent = String(e);
    });

  root.append(zone, pasteButton, zoneSaid, zoneErr, form);
  return { root };
}
