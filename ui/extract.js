// Extract: the selected text of a note becomes a note of its own, tagged with where it came from.
// This is the modal where the new note is filled in, the same form as the editor (title, tags, text).
// Nothing is committed until Extract is pressed, and then only the new note: the note the text came
// from changes in its editor, and is saved the way any change to it is.

import { EditorView, basicSetup } from 'codemirror';
import { el } from './dom.js';
import { languageFor } from './lang/language.js';
import { tagsEditor } from './tags.js';

/** What takes the place of the extracted text. The title cannot hold a quote: the backend refuses one. */
export const transcludeOf = (title) => `<transclude note="${title}"/>`;

/**
 * Show the form in `dialogEl`. `commit(note)` saves the new note and rejects with the reason it
 * could not; `done(title)` runs once it has, with the title it was given.
 */
export function openExtract(dialogEl, { text, contentType, source, commit, done }) {
  const note = { id: crypto.randomUUID(), title: '', content_type: contentType, tags: [source], fields: [], content: text };

  const titleInput = el('input', '', { type: 'text', name: 'title', autocomplete: 'off' });
  const titleLabel = el('label', 'Title: ');
  titleLabel.append(titleInput);
  const tags = tagsEditor(() => note.tags);
  tags.paint();
  const host = el('div');
  const editor = new EditorView({ doc: text, extensions: [basicSetup, languageFor(contentType), EditorView.lineWrapping], parent: host });
  const err = el('p', '', { role: 'alert' });
  const cancel = el('button', 'Cancel', { type: 'button' });
  cancel.addEventListener('click', () => dialogEl.close());

  const form = el('form', '', { method: 'dialog' });
  form.append(el('h2', 'EXTRACT-TRANSCLUSION'), titleLabel, tags.el, host, err, el('button', 'Extract', { type: 'submit' }), ' ', cancel);
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    note.title = titleInput.value.trim();
    if (!note.title) return void (err.textContent = 'Give the new note a title: the text is replaced by a transclusion of it, by title.');
    note.content = editor.state.doc.toString();
    try {
      await commit(note);
    } catch (ex) {
      return void (err.textContent = String(ex));
    }
    dialogEl.close();
    done(note.title);
  });

  dialogEl.addEventListener('close', () => editor.destroy(), { once: true });
  dialogEl.replaceChildren(form);
  dialogEl.showModal();
  titleInput.focus();
}
