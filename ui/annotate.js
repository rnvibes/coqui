// Annotate: text selected in a file being viewed is kept as a quote in a note of its own. An icon appears at the
// end of the selection; pressing it opens a small form beside it (an empty title, the quote, and the file it came
// from). Nothing is saved until Save. The note is tagged with the file's name and has its path in a field.

import { EditorView, basicSetup } from 'codemirror';
import { el, icon } from './dom.js';
import { languageFor } from './lang/language.js';

/** The field that says which file a note's content was captured from. */
export const CAPTURED_PATH = 'coqui:captured-path';

/**
 * `text` as a block quote, ready to be written under. `<` and `&` are written as entities: a quote of text that talks of
 * a tag must not become one.
 */
export function quoteOf(text) {
  const lines = text
    .replace(/\r\n?/g, '\n')
    .trim()
    .split('\n')
    .map((line) => line.trimEnd().replace(/&/g, '&amp;').replace(/</g, '&lt;'));
  return lines.map((line) => (line ? `> ${line}` : '>')).join('\n') + '\n\n';
}

/** Append `quoteOf(text)` to `existingContent`, separated by `<hr />`. */
export function appendQuoteContent(existingContent, text) {
  const base = (existingContent || '').replace(/\s+$/, '');
  const quote = quoteOf(text);
  return base ? `${base}\n\n<hr />\n\n${quote}` : quote;
}

/** The folder of a path, shortened to its last folder: `…/coqui`. */
export function folderOf(path) {
  const parts = path.split('/').filter(Boolean);
  parts.pop();
  return parts.length === 0 ? '/' : parts.length === 1 ? `/${parts[0]}` : `…/${parts[parts.length - 1]}`;
}

/**
 * Show an icon at the end of whatever is selected inside `page`, in `host` (which must be positioned). Pressing it calls
 * `onPick(text, at)`: the selected text, and where the icon is, as `{ left, top }` in `host`. Ends with `signal`.
 */
export function watchSelection(page, host, { onPick, signal }) {
  const button = el('button', '', { type: 'button', className: 'annotate-icon', title: 'Keep the selection as a quote in a new note', hidden: true });
  button.setAttribute('aria-label', 'Annotate the selection');
  button.append(icon('quotes'));
  host.append(button);
  button.addEventListener('mousedown', (e) => e.preventDefault()); // keep the selection

  let busy = false; // the form is open: the selection is not the page's to watch
  const place = () => {
    const sel = document.getSelection();
    if (busy || !sel || sel.rangeCount === 0 || sel.isCollapsed || !sel.toString().trim()) {
      button.hidden = true;
      return;
    }
    const range = sel.getRangeAt(0);
    const rects = range.getClientRects();
    const last = rects[rects.length - 1];
    if (!page.contains(range.commonAncestorContainer) || !last) {
      button.hidden = true;
      return;
    }
    const box = host.getBoundingClientRect();
    button.style.left = `${last.right - box.left + 4}px`;
    button.style.top = `${last.bottom - box.top - 4}px`;
    button.hidden = false;
  };
  let timer;
  document.addEventListener(
    'selectionchange',
    () => {
      clearTimeout(timer);
      timer = setTimeout(place, 120); // a drag is not finished at every step of it
    },
    { signal },
  );
  signal.addEventListener('abort', () => clearTimeout(timer));
  button.addEventListener('click', () => {
    const text = document.getSelection().toString();
    if (!text.trim()) return;
    const at = { left: button.offsetLeft, top: button.offsetTop + button.offsetHeight };
    busy = true;
    button.hidden = true;
    onPick(text, at, () => {
      busy = false;
      place();
    });
  });
}

/** What a BibTeX field is called in the form: `booktitle` is "Book title", `isbn` "ISBN". */
const CITATION_LABELS = { author: 'Authors', editor: 'Editors', booktitle: 'Book title', howpublished: 'How published', isbn: 'ISBN', issn: 'ISSN', doi: 'DOI', url: 'URL', eprint: 'arXiv id', archiveprefix: 'Archive' };
export function citationFieldLabel(name) {
  return CITATION_LABELS[name] ?? name.charAt(0).toUpperCase() + name.slice(1);
}

/**
 * The form, in `host` at `at`. `commit(note)` saves the new note and rejects with the reason it could not; `done(title)`
 * runs once it has. `closed()` runs when the form goes, saved or not.
 */
export function openAnnotate(
  host,
  { text, path, name, at, existing = null, fresh = null, citationTag = null, citation = null, onSaveCitation = null, commit, done, closed },
) {
  const withCitationTag = (tags) => {
    const out = [...tags];
    if (citationTag && !out.includes(citationTag)) out.push(citationTag);
    return out;
  };
  // `fresh` is what @:/template/annotation makes (see stage.js); without it, the built-in start
  const freshNote = () =>
    fresh
      ? { id: crypto.randomUUID(), title: '', tags: [...fresh.tags], fields: fresh.fields.map((f) => ({ ...f })), content: fresh.content }
      : {
          id: crypto.randomUUID(),
          title: '',
          tags: citationTag ? [citationTag] : [name],
          fields: [{ name: CAPTURED_PATH, text: path }],
          content: quoteOf(text),
        };
  let existingNote = existing;
  let note = existingNote
    ? {
        id: existingNote.id,
        title: existingNote.title,
        tags: withCitationTag(existingNote.tags || []),
        fields: (existingNote.fields || []).map((f) => ({ ...f })),
        content: appendQuoteContent(existingNote.content, text),
      }
    : freshNote();

  const titleInput = el('input', '', { type: 'text', name: 'title', value: note.title, autocomplete: 'off' });
  const titleLabel = el('label', 'Title: ');
  titleLabel.append(titleInput);
  const where = el('p', `Path: ${folderOf(path)}`, { className: 'annotate-path', title: path });
  const editorHost = el('div', '', { className: 'annotate-text' });
  const editor = new EditorView({ doc: note.content, extensions: [basicSetup, languageFor('text/vnd.coqui'), EditorView.lineWrapping], parent: editorHost });
  const err = el('p', '', { role: 'alert' });
  const newNote = el('button', 'New note', { type: 'button', hidden: !existingNote });
  const cancel = el('button', 'Cancel', { type: 'button' });

  // not a form: this sits inside the viewer's own form, whose buttons close the window
  const form = el('div', '', { className: 'annotate-form', role: 'form' });
  const save = el('button', 'Save', { type: 'button' });

  // the file's reference, in BibTeX's terms: its type, then the fields that type asks for (as the backend lists them,
  // see `field_order`), then any others it has; a change of type lays the form out again and keeps what was typed
  let citationSection = null;
  let readCitation = null;
  if (citationTag && citation) {
    citationSection = el('details', '', { className: 'annotate-citation', open: true });
    citationSection.append(el('summary', `Citation: ${citationTag}`));
    const grid = el('div', '', { className: 'annotate-citation-grid' });
    const values = { ...(citation.fields || {}) };
    const typeSelect = el('select', '', { name: 'entrytype' });
    for (const t of citation.types || []) typeSelect.append(el('option', t, { value: t, selected: t === citation.entry_type }));
    const paint = () => {
      const order = citation.orders?.[typeSelect.value] ?? [];
      const names = [...order, ...Object.keys(values).filter((n) => values[n] && !order.includes(n))];
      const typeRow = el('label', 'Type: ', { className: 'annotate-citation-row' });
      typeRow.append(typeSelect);
      grid.replaceChildren(typeRow);
      for (const name of names) {
        const input = el('input', '', { type: 'text', name, value: values[name] ?? '', autocomplete: 'off' });
        input.addEventListener('input', () => {
          values[name] = input.value;
        });
        const row = el('label', `${citationFieldLabel(name)}: `, { className: 'annotate-citation-row' });
        row.append(input);
        grid.append(row);
      }
    };
    typeSelect.addEventListener('change', paint);
    paint();
    citationSection.append(grid);
    readCitation = () => ({ entryType: typeSelect.value, fields: { ...values } });
  }

  form.append(el('h3', 'Annotate'), titleLabel, where, editorHost);
  if (citationSection) form.append(citationSection);
  form.append(err, save, ' ', newNote, ' ', cancel);

  newNote.addEventListener('click', () => {
    existingNote = null;
    note = freshNote();
    titleInput.value = '';
    editor.dispatch({ changes: { from: 0, to: editor.state.doc.length, insert: note.content } });
    newNote.hidden = true;
    err.textContent = '';
    titleInput.focus();
  });

  const close = () => {
    editor.destroy();
    form.remove();
    closed();
  };
  cancel.addEventListener('click', close);
  // Esc closes this form, not the window under it
  form.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  });
  // Tab from the title goes to the end of the quote, to write under it
  titleInput.addEventListener('keydown', (e) => {
    if (e.key !== 'Tab' || e.shiftKey) return;
    e.preventDefault();
    editor.focus();
    editor.dispatch({ selection: { anchor: editor.state.doc.length }, scrollIntoView: true });
  });
  titleInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      void commitNote();
    }
  });
  save.addEventListener('click', () => void commitNote());
  async function commitNote() {
    const nextTitle = titleInput.value.trim();
    if (!nextTitle) return void (err.textContent = 'Give the note a title.');
    if (existingNote && nextTitle !== existingNote.title) {
      note = { ...freshNote(), title: nextTitle };
    } else {
      note.title = nextTitle;
    }
    note.content = editor.state.doc.toString();
    try {
      if (onSaveCitation && readCitation) await onSaveCitation(readCitation());
      await commit(note);
    } catch (ex) {
      return void (err.textContent = String(ex));
    }
    close();
    done(note.title);
  }

  host.append(form);
  form.style.left = `${Math.max(8, Math.min(at.left, host.clientWidth - form.offsetWidth - 8))}px`;
  form.style.top = `${at.top + 6}px`;
  if (existingNote) {
    editor.focus();
    editor.dispatch({ selection: { anchor: editor.state.doc.length }, scrollIntoView: true });
  } else {
    titleInput.focus();
  }
}
