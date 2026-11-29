// An image kept in the vault, as a page shows it: a thumbnail. Pressed (or Enter on it), it opens the image's note in a
// modal, in view mode: its picture as the backend draws it, then its title, tags and fields, none of them editable.
// The backend marks such an image with `data-note-id` (see `note_image` in markup/passes.rs); an image of a file on disk,
// or of a link, is left as the page drew it.

import { el } from './dom.js';

/** `call(command, args)` is the backend. */
export function addImageThumbs(target, call) {
  for (const img of target.querySelectorAll('img[data-note-id]')) {
    if (img.dataset.thumb) continue;
    img.dataset.thumb = '1';
    img.classList.add('image-thumb');
    // a size the tag gives (`<image note="…" width="90%"/>`, drawn as its style) is the size it is shown at, not a thumbnail's
    if (img.style.width || img.style.height) img.classList.add('sized');
    img.tabIndex = 0;
    img.setAttribute('role', 'button');
    const open = (e) => {
      e.preventDefault();
      e.stopPropagation();
      void openImageNote(call, img.dataset.noteId);
    };
    img.addEventListener('click', open);
    img.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === ' ') open(e);
    });
  }
}

/** The modal for the image note `id`. Closes on Escape, on the backdrop, and on its button. */
export async function openImageNote(call, id) {
  if (document.querySelector('dialog.image-modal')) return;
  let note;
  let page;
  try {
    note = await call('get_note', { id });
    page = await call('render', { content: '', contentType: note.content_type, noteId: note.id });
  } catch (e) {
    console.error('could not open the image note', e);
    return;
  }
  const dialog = el('dialog', '', { className: 'image-modal' });
  const close = el('button', 'Close', { type: 'button', className: 'image-modal-close' });
  close.addEventListener('click', () => dialog.close());
  const picture = el('div', '', { className: 'image-modal-picture' });
  picture.innerHTML = page;
  const details = el('div', '', { className: 'image-modal-details' });
  details.append(el('h2', note.title, { className: 'image-modal-title' }));
  if (note.tags.length) details.append(el('div', note.tags.map((t) => `#${t}`).join(' '), { className: 'image-modal-tags' }));
  const fields = el('dl', '', { className: 'image-modal-fields' });
  for (const f of note.fields) fields.append(el('dt', f.name), el('dd', f.text));
  if (note.fields.length) details.append(fields);
  dialog.append(close, picture, details);
  // a press on the backdrop (the dialog itself, outside what it holds) closes it
  dialog.addEventListener('click', (e) => {
    if (e.target === dialog) dialog.close();
  });
  dialog.addEventListener('close', () => dialog.remove(), { once: true });
  document.body.append(dialog);
  dialog.showModal();
}
