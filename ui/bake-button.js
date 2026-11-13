// The button on a draft script's box. The backend draws `<script draft>` as a box (`div.draft`) holding the text the
// script made, and stamps it with where the script is (`data-bake-at`) and the note it is in (`data-bake-note`) when
// that text can be kept; this adds the button that keeps it.

import { el, icon } from './dom.js';

/** `onBake(noteId, at)` runs when a button is pressed. */
export function addBakeButtons(target, onBake) {
  for (const box of target.querySelectorAll('div.draft[data-bake-at][data-bake-note]')) {
    if (box.querySelector('button.draft-bake')) continue;
    const button = el('button', ' Keep in the note', { type: 'button', className: 'draft-bake', title: 'Write this text into the note, under the script, and switch the script off' });
    button.prepend(icon('check'));
    const [noteId, at] = [box.dataset.bakeNote, Number(box.dataset.bakeAt)];
    button.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      onBake(noteId, at);
    });
    box.append(button);
  }
}
