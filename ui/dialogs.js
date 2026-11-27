// Questions asked in the page's dialog.

import { el } from './dom.js';

/** A modal question. Resolves true only for the button that does the thing; Esc and Cancel say no,
 *  and Cancel is the button that has the focus, so a stray Enter does nothing. */
export function askConfirm(dialogEl, heading, text, label) {
  return new Promise((resolve) => {
    const form = el('form', '', { method: 'dialog' });
    const yes = el('button', label, { type: 'submit' });
    const no = el('button', 'Cancel', { type: 'button' });
    let settled = false;
    // answer from the buttons themselves; the dialog's own close event (Esc) is the fallback
    const finish = (answer) => {
      if (settled) return;
      settled = true;
      resolve(answer);
      if (dialogEl.open) dialogEl.close();
    };
    form.append(el('h2', heading), el('p', text), yes, ' ', no);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      finish(true);
    });
    no.addEventListener('click', () => finish(false));
    dialogEl.addEventListener('close', () => finish(false), { once: true });
    dialogEl.replaceChildren(form);
    dialogEl.showModal();
    no.focus();
  });
}

/** What to do about parts of a note changed both here and elsewhere: 'mine', 'copy', or null to leave it unsaved. */
export function askConflict(dialogEl, names, mayCopy = true) {
  return new Promise((resolve) => {
    const form = el('form', '', { method: 'dialog' });
    const copy = el('button', 'Keep both', { type: 'button', title: 'Save yours as a note of its own, and keep this one as it is in the vault' });
    const mine = el('button', 'Use mine', { type: 'button', title: 'Save yours over the other change' });
    const no = el('button', 'Cancel', { type: 'button' });
    const finish = (answer) => {
      resolve(answer); // only the first answer counts
      if (dialogEl.open) dialogEl.close();
    };
    copy.addEventListener('click', () => finish('copy'));
    mine.addEventListener('click', () => finish('mine'));
    no.addEventListener('click', () => finish(null));
    copy.hidden = !mayCopy;
    form.append(el('h2', 'This note was changed elsewhere'), el('p', `Both changed: ${names.join(', ')}.`), copy, ' ', mine, ' ', no);
    dialogEl.addEventListener('close', () => finish(null), { once: true });
    dialogEl.replaceChildren(form);
    dialogEl.showModal();
    (mayCopy ? copy : mine).focus();
  });
}
