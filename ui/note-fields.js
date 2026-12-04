// The fields of the note being edited: one row each, with its value to change and a button to remove it, and a row to add
// one. A blank setting of a chat shows in grey what it comes to.

import { invoke } from './bridge.js';
import { el, icon } from './dom.js';
import { straightQuotes } from './quotes.js';

// a field as the page keeps it: `when` is what the backend says of a time of day, `floating` or its zone
export const fieldShape = (f) => ({ name: f.name, text: f.text, when: f.when ?? null });

/** The fields of `note`, edited in `el`; what is being typed is said by `toast` (and taken back by `clearToast`). */
export function createFieldsEditor({ el: fieldsEl, note, toast, clearToast }) {

  // A value is a box of one line that grows as the text wraps at its border (and shrinks again). Enter confirms it, as it does
  // in a line; Shift+Enter is a new line in it.
  function grow(box) {
    box.style.height = 'auto';
    box.style.height = `${box.scrollHeight}px`;
  }
  function valueBox(text, placeholder = '') {
    const box = el('textarea', '', { value: text, rows: 1, className: 'field-value', autocomplete: 'off', placeholder, spellcheck: false });
    box.addEventListener('input', () => grow(box));
    box.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) e.preventDefault();
    });
    return box;
  }
  const growAll = () => {
    for (const box of fieldsEl.querySelectorAll('textarea.field-value')) grow(box);
  };
  // the width changes with the window, and is nothing while the editor is hidden: grown again when it is known
  // (the grid has no box of its own, its rows being cells of the form around it: that is what is watched)
  new ResizeObserver(growAll).observe(fieldsEl.parentElement ?? fieldsEl);

  // What is not built yet, said in red where it would be, with the decision it waits for.
  const FLOATING_TODO =
    'not implemented: the zone button (it shows after hovering 3 seconds) and its zone picker. ' +
    'Decision required: adding a zone keeps the reading (15:00 here becomes 15:00 there) rather than converting the moment (15:00 here becomes 18:00 there). ' +
    "Also not implemented: a change of this computer's zone while the app is open is noticed only when the vault is next opened.";
  const ZONED_TODO =
    'not implemented: decision required: a date-time control cannot show this time in your own zone; it edits the reading in the time’s zone and keeps the zone.';

  // The (:key value) of the field being edited, in the modeline's toast while its inputs have focus.
  let fieldToast = null;
  function sayField(key, value) {
    fieldToast = key ? toast(`(:${key}${value ? ` ${value}` : ''})`, { sticky: true }) : (clearToast(fieldToast), null);
  }
  function unsayField() {
    clearToast(fieldToast);
    fieldToast = null;
  }
  // an expression's quotes are straight, whatever macOS made of them; the caret stays where it is
  fieldsEl.addEventListener('input', (e) => {
    const box = e.target;
    if (!box.classList?.contains('field-value')) return;
    const plain = straightQuotes(box.value);
    if (plain === box.value) return;
    const { selectionStart, selectionEnd } = box;
    box.value = plain;
    box.setSelectionRange(selectionStart, selectionEnd);
  }, true);

  /** What each blank setting of a chat (or the chat template) comes to, as the note was last saved: shown in grey. */
  let inherited = {};
  function paintInherited() {
    for (const input of fieldsEl.querySelectorAll('.field-value[data-field]')) {
      input.placeholder = inherited[input.dataset.field] ?? '';
    }
  }
  function loadInherited() {
    if (note.content_type !== 'vnd.note-chat' && note.title !== '@:/template/chat') return;
    invoke('chat_inherited_settings', { noteId: note.id }).then((pairs) => {
      inherited = Object.fromEntries(pairs);
      paintInherited();
    }, () => {});
  }

  // the row that adds a field, as it was last drawn
  let pending = null;

  /** Make the field typed in the new row a field of the note, as the + button does. Whether there was one to make. */
  function commit() {
    const name = pending?.nameIn.value.trim();
    if (!name) return false;
    const text = pending.valueIn.value;
    const existing = note.fields.find((f) => f.name === name);
    if (existing) {
      existing.text = text;
      toast(`Changed the value of “${name}”.`);
    } else note.fields.push({ name, text });
    paintFields();
    return true;
  }

  function paintFields() {
    fieldsEl.replaceChildren();
    loadInherited();
    note.fields.forEach((f, index) => {
      const input = valueBox(f.text);
      input.dataset.field = f.name;
      input.placeholder = inherited[f.name] ?? '';
      input.addEventListener('input', () => {
        f.text = input.value;
        sayField(f.name, f.text);
      });
      input.addEventListener('focus', () => sayField(f.name, f.text));
      input.addEventListener('blur', unsayField);
      // the key is changed where it is written: a field is renamed in place, not removed and added again
      const label = el('input', '', { type: 'text', value: f.name, className: 'field-key', autocomplete: 'off', title: 'Rename field' });
      label.setAttribute('aria-label', `Field name: ${f.name}`);
      label.addEventListener('change', () => {
        const name = label.value.trim();
        if (!name || name === f.name) {
          label.value = f.name;
          return;
        }
        if (note.fields.some((other) => other !== f && other.name === name)) {
          toast(`There is already a field “${name}”.`);
          label.value = f.name;
          return;
        }
        f.name = name;
        input.dataset.field = name;
        label.setAttribute('aria-label', `Field name: ${name}`);
      });
      const remove = el('button', '', { type: 'button', title: 'Remove field', ariaLabel: 'Remove field' });
      remove.append(icon('trash-simple'));
      remove.addEventListener('click', () => {
        note.fields.splice(index, 1);
        paintFields();
      });
      const actions = el('span', '', { className: 'field-actions' });
      actions.append(remove);
      if (f.when) {
        actions.append(' ', el('span', f.when, { className: 'field-when' }));
      }
      fieldsEl.append(label, input, actions);
      if (f.when) {
        fieldsEl.append(el('div', f.when === 'floating' ? FLOATING_TODO : ZONED_TODO, { className: 'not-implemented' }));
      }
    });

    const nameIn = el('input', '', { type: 'text', placeholder: 'Key', className: 'field-key', autocomplete: 'off' });
    const valueIn = valueBox('', 'Value');
    const add = el('button', '', { type: 'button', title: 'New field', ariaLabel: 'New field' });
    add.append(icon('plus'));
    pending = { nameIn, valueIn };
    const doAdd = () => {
      if (!nameIn.value.trim()) {
        toast('Give the field a key first.');
        nameIn.focus();
        return;
      }
      if (commit()) fieldsEl.querySelector('input[placeholder="Key"]').focus();
    };
    add.addEventListener('click', doAdd);
    nameIn.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        valueIn.focus();
      }
    });
    valueIn.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault();
        doAdd();
      }
    });
    const addActions = el('span', '', { className: 'field-actions' }); // the same cell as a field's trash button
    addActions.append(add);
    const sayAdd = () => {
      const k = nameIn.value.trim();
      sayField(k, valueIn.value);
    };
    nameIn.addEventListener('input', sayAdd);
    valueIn.addEventListener('input', sayAdd);
    for (const input of [nameIn, valueIn]) {
      input.addEventListener('focus', sayAdd);
      input.addEventListener('blur', unsayField);
    }
    fieldsEl.append(nameIn, valueIn, addActions);
    growAll();
  }
  // `commit` is for a save made with a field typed in the new row and not yet added: it is a field, not something to lose
  return { paint: paintFields, commit };
}
