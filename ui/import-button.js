// The button over an image of a file on disk: it brings the image into the vault. The backend marks
// such an image (`data-import-at`, where its tag is, and `data-import-note`, the note it is written in), and
// only those; this wraps each in a box and puts the button in its upper right corner, shown on hover.

import { el, icon } from './dom.js';

/** `onImport(noteId, at)` runs when a button is pressed. */
export function addImportButtons(target, onImport) {
  for (const img of target.querySelectorAll('img[data-import-at][data-import-note]')) {
    const box = el('span', '', { className: 'importable' });
    // a width in percent is of the page, not of the box that now holds the image: the box takes it, and the image fills the box
    // (the size is the image's style: `<image width="50%">` is `width: 50%`, and a height given with it is kept as asked)
    const width = img.style.width;
    if (width.endsWith('%')) {
      box.style.width = width;
      img.style.width = '100%';
    }
    img.replaceWith(box);
    const button = el('button', '', { type: 'button', className: 'import-image', title: 'Keep this image in the vault' });
    button.setAttribute('aria-label', 'Keep in vault');
    button.append(icon('box-arrow-down'));
    const [noteId, at] = [img.dataset.importNote, Number(img.dataset.importAt)];
    button.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      onImport(noteId, at);
    });
    box.append(img, button);
  }
}
