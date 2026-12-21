// The top of the Library panel, where a reference is added: a dropzone that is also a button (a file dropped on it, or
// chosen when it is pressed, is scanned and its reference made, see `ensure_citation`), and a form that makes a
// reference of no file from an entry typed in BibTeX's terms (see `new_reference`).

import { listen } from './bridge.js';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { citationFieldLabel } from './annotate.js';
import { el, icon } from './dom.js';

/** The files that can be sources: what the viewer scans for a reference. */
const SOURCE = /\.(pdf|epub)$/i;

// The window, not the page, is told of a file dropped on it (with the paths, which a page's own drop never has): the one
// dropzone shown takes it if it lands there.
let shown = null; // { zone, add(path) }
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
  const zone = el('button', '', { type: 'button', className: 'library-drop', title: 'Drop a PDF or EPUB here, or press to choose one' });
  const zoneText = el('span', 'Drop a PDF or EPUB, or choose one');
  zone.append(icon('file-arrow-down'), zoneText);
  const zoneErr = el('p', '', { role: 'alert', className: 'library-error' });
  let adding = false;
  const add = async (path) => {
    if (adding) return;
    zoneErr.textContent = '';
    if (!SOURCE.test(path)) return void (zoneErr.textContent = 'Only a PDF or an EPUB can be added as a source.');
    adding = true;
    zone.classList.add('working');
    zoneText.textContent = `Reading ${path.split('/').pop()}…`;
    try {
      // a file that has a reference already has it opened
      const cite = await call('ensure_citation', { path });
      await show(cite.title);
    } catch (e) {
      zoneErr.textContent = String(e);
    } finally {
      adding = false;
      zone.classList.remove('working');
      zoneText.textContent = 'Drop a PDF or EPUB, or choose one';
    }
  };
  zone.addEventListener('click', async () => {
    let path;
    try {
      path = await openDialog({ title: 'Add a source', multiple: false, filters: [{ name: 'PDF or EPUB', extensions: ['pdf', 'epub'] }] });
    } catch (e) {
      return void (zoneErr.textContent = String(e));
    }
    if (typeof path === 'string') void add(path);
  });
  shown = { zone, add };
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

  root.append(zone, zoneErr, form);
  return { root };
}
