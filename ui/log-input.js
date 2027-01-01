// The compact note editors of an `<interstitial-log/>`: the box at its top, which the backend timestamps, and an entry that is
// edited in its place. Under each time are two buttons: the pencil writes as the page looks (live mode), `</>` as plain Rana.
import { Compartment, EditorState, Prec } from '@codemirror/state';
import { EditorView, keymap } from '@codemirror/view';
import { insertNewlineAndIndent } from '@codemirror/commands';
import { noteEditorExtensions } from './note-editor.js';
import { live } from './live.js';
import { el, icon } from './dom.js';

const editors = new WeakMap(); // by host: { view, source(), finished }
let boxSource = false; // the box is drawn again after every entry, and stays in the mode it was put in

const BOX = '[data-log-note]';
const EDIT = '[data-log-edit]';
const hosts = (target, which = `${BOX}, ${EDIT}`) => [...target.querySelectorAll(which)].filter((host) => editors.has(host));

/** Focus the journal's editor when the rendered log requests it, unless an entry is being edited. */
export function focusLogInput(target) {
  if (hosts(target).some((host) => editors.get(host).view.hasFocus)) return;
  const host = target.querySelector('[data-log-note][data-log-focus]');
  if (host) editors.get(host)?.view.focus();
}

/** An unfinished entry keeps the landing on its day when midnight passes. */
export function logInputText(target) {
  return hosts(target).map((host) => editors.get(host).view.state.doc.toString()).join('\n');
}

/** What is being written in the logs of `target`, to be put back with `restoreLogDrafts` when the page is drawn again. */
export function logDrafts(target) {
  return hosts(target).filter((host) => !editors.get(host).finished).map((host) => {
    const { view, source } = editors.get(host);
    const { logNote, logEdit } = host.dataset;
    return { box: logNote, edit: logEdit, note: host.dataset.logEditNote, was: host.logWas, source: source(), text: view.state.doc.toString(), selection: view.state.selection, focused: view.hasFocus };
  });
}

export function restoreLogDrafts(target, drafts) {
  for (const draft of drafts) {
    let host;
    if (draft.box !== undefined) {
      host = hosts(target, BOX).find((h) => h.dataset.logNote === draft.box);
      if (host && draft.text) editors.get(host).view.dispatch({ changes: { from: 0, to: editors.get(host).view.state.doc.length, insert: draft.text }, selection: draft.selection });
    } else {
      const row = [...target.querySelectorAll('tr[data-log-entry]')].find((r) => r.dataset.logEntry === draft.edit && r.dataset.logEntryNote === draft.note);
      host = row?.openLogEntry?.(draft);
    }
    if (host && draft.focused) editors.get(host).view.focus();
  }
}

/**
 * An editor in `host`. Enter submits; Shift+Enter inserts a newline. The note's core supplies all other editing behavior.
 * `submit(text, finished)` calls `finished` once the text is kept: until then a page drawn again keeps it in the editor.
 */
function mountEditor(host, { doc = '', selection, source, label, call, liveOptions, noteId, submit, cancel, height }) {
  let submitting = false;
  let isSource = source;
  const editable = new Compartment();
  const writing = new Compartment();
  const mode = () => (isSource ? [] : live({ ...liveOptions, show: (content, parts) => call('live_parts', { content, parts, noteId }), about: () => noteId }));
  const send = () => {
    if (view.composing || submitting) return true;
    submitting = true;
    view.dispatch({ effects: editable.reconfigure(EditorView.editable.of(false)) });
    Promise.resolve(submit(view.state.doc.toString().trim(), () => { editor.finished = true; })).finally(() => {
      submitting = false;
      if (host.isConnected) view.dispatch({ effects: editable.reconfigure(EditorView.editable.of(true)) });
    });
    return true;
  };
  const view = new EditorView({
    parent: host,
    doc,
    selection,
    extensions: [
      Prec.highest(keymap.of([
        { key: 'Enter', run: send },
        { key: 'Shift-Enter', run: insertNewlineAndIndent },
        { key: 'Escape', run: cancel },
      ])),
      editable.of(EditorView.editable.of(true)),
      EditorState.transactionFilter.of((tr) => submitting && tr.docChanged ? [] : tr),
      noteEditorExtensions({ contentType: 'text/vnd.coqui', call }),
      writing.of(mode()),
      EditorView.contentAttributes.of({ 'aria-label': label, 'aria-multiline': 'true' }),
      EditorView.theme({
        '&': height,
        '.cm-scroller': { overflow: 'auto' },
        '.cm-content': { minHeight: '100%' },
      }),
    ],
  });
  const editor = {
    view,
    finished: false,
    send,
    source: () => isSource,
    setSource(on) {
      isSource = on;
      view.dispatch({ effects: writing.reconfigure(mode()) });
      view.focus();
    },
  };
  editors.set(host, editor);
  // Rendered logs can also live in stages and extracted views. Retire the editor when its host leaves the document.
  const observer = new MutationObserver(() => {
    if (host.isConnected) return;
    observer.disconnect();
    editors.delete(host);
    view.destroy();
  });
  observer.observe(host.ownerDocument.body, { childList: true, subtree: true });
  return editor;
}

/** The two buttons under a time. `press(source)` is a click on one; `paint(null | source)` shows which mode is on. */
function addTools(cell, titles, press) {
  const button = (name, title, source) => {
    const b = el('button', '', { type: 'button', title });
    b.setAttribute('aria-label', title);
    b.append(icon(name));
    b.addEventListener('mousedown', (e) => e.preventDefault()); // the editor keeps the focus
    b.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      press(source);
    });
    return b;
  };
  const [rich, plain] = [button('note-pencil', titles[0], false), button('code', titles[1], true)];
  const tools = el('div', '', { className: 'interstitial-tools' });
  tools.append(rich, plain);
  cell.append(tools);
  return (source) => {
    rich.setAttribute('aria-pressed', String(source === false));
    plain.setAttribute('aria-pressed', String(source === true));
  };
}

/**
 * The editors and buttons of the logs in `target`. `onEntry(noteId, text, finished)` logs a new entry; `onEdit({ noteId, field,
 * was, text }, finished)` writes one again; `readEntry(noteId, field)` gives an entry's text, or null.
 */
export function addLogInputs(target, { onEntry, onEdit, readEntry, call, liveOptions }) {
  for (const cell of target.querySelectorAll('td.interstitial-now')) startClock(cell);
  for (const box of target.querySelectorAll('input[data-log-note]')) {
    const noteId = box.dataset.logNote;
    const host = el('div', '', { className: 'interstitial-log-input' });
    host.dataset.logNote = noteId;
    if (box.hasAttribute('data-log-focus')) host.dataset.logFocus = '';
    box.replaceWith(host);
    const editor = mountEditor(host, {
      doc: box.value,
      source: boxSource,
      label: 'Journal entry',
      call,
      liveOptions,
      noteId,
      height: { height: 'calc(3lh + 8px)' },
      submit: (text, finished) => text && onEntry(noteId, text, finished),
      cancel: (view) => { view.contentDOM.blur(); return true; },
    });
    const cell = host.closest('tr')?.querySelector('td.interstitial-now');
    if (!cell) continue;
    const paint = addTools(cell, ['Write as the page looks', 'Write as plain Rana text'], (source) => {
      boxSource = source;
      editor.setSource(source);
      paint(source);
    });
    paint(boxSource);
  }
  for (const row of target.querySelectorAll('tr[data-log-entry]')) addEntryEditor(row, { onEdit, readEntry, call, liveOptions });
}

/** An entry's buttons open it in its place; the one that is on, pressed again, keeps it as Enter does. */
function addEntryEditor(row, { onEdit, readEntry, call, liveOptions }) {
  const { logEntry: field, logEntryNote: noteId } = row.dataset;
  const text = row.querySelector('td.interstitial-text');
  let host = null;
  let opening = false;
  const close = () => {
    host?.remove();
    host = null;
    row.classList.remove('is-editing');
    paint(null);
  };
  const open = ({ was, source, text: doc = was, selection }) => {
    host = el('div', '', { className: 'interstitial-log-input' });
    host.dataset.logEdit = field;
    host.dataset.logEditNote = noteId;
    host.logWas = was;
    text.append(host);
    row.classList.add('is-editing'); // hides the entry as it is read
    mountEditor(host, {
      doc,
      selection: selection ?? { anchor: doc.length },
      source,
      label: `Entry of ${field}`,
      call,
      liveOptions,
      noteId,
      height: { minHeight: 'calc(3lh + 8px)' },
      submit: (now, finished) => (now === was.trim() ? close() : onEdit({ noteId, field, was, text: now }, finished)),
      cancel: () => { close(); return true; },
    });
    paint(source);
    return host;
  };
  const paint = addTools(row.querySelector('td.interstitial-time'), ['Edit entry', 'Edit entry as plain Rana text'], async (source) => {
    const editor = host && editors.get(host);
    if (editor) {
      if (editor.source() === source) return void editor.send();
      editor.setSource(source);
      return paint(source);
    }
    if (opening) return;
    opening = true;
    try {
      const was = await readEntry(noteId, field);
      if (was !== null && row.isConnected) editors.get(open({ was, source })).view.focus();
    } finally {
      opening = false;
    }
  });
  paint(null);
  row.openLogEntry = open;
}

/**
 * The clock in the entry row: the time an entry made now will have (the hour without a zero, the minutes with one, as
 * the log shows the others), kept up to date while the page is there. Its colon blinks, so it is the one that is live.
 */
export function startClock(cell) {
  const part = (className, text) => {
    const span = document.createElement('span');
    span.className = className;
    span.textContent = text;
    return span;
  };
  const [hours, colon, minutes] = [part('clock-h', ''), part('clock-colon', ':'), part('clock-m', '')];
  cell.replaceChildren(hours, colon, minutes);
  let shown = '';
  const tick = () => {
    if (!cell.isConnected) return clearInterval(timer); // the page was drawn again
    const now = new Date();
    const text = `${now.getHours()}:${String(now.getMinutes()).padStart(2, '0')}`;
    if (text === shown) return;
    shown = text;
    hours.textContent = String(now.getHours());
    minutes.textContent = String(now.getMinutes()).padStart(2, '0');
  };
  const timer = setInterval(tick, 1000);
  tick();
}
