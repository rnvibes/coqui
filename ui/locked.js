// Notes locked with a password (src-tauri/src/locked.rs): the dialogs that ask for one, the box that stands in a locked note's
// place, and the drawn page kept with an open note for its exports. A password goes from its box to the backend and nowhere else.
import { el } from './dom.js';
import { pageOf, realSetters } from './html-export.js';

/** The same password however the keyboard made its letters. An exported file does the same. */
const typed = (input) => input.value.normalize('NFC');

const passwordBox = (label, name) => {
  const input = el('input', '', { type: 'password', name, autocomplete: 'off', required: true });
  const row = el('label', `${label} `);
  row.append(input);
  const p = el('p');
  p.append(row);
  return { input, row: p };
};

/**
 * Ask in `dialog`: `boxes` are `[label, name]`, the ones named `again` must be as the one before. `act(values)` does it, and what
 * it throws is said in the dialog, which stays. Resolves with what it gave, or null when it was let be.
 */
function ask(dialog, { heading, text = [], boxes, label, act }) {
  return new Promise((resolve) => {
    const form = el('form', '', { method: 'dialog' });
    const made = boxes.map(([l, name]) => ({ name, ...passwordBox(l, name) }));
    const said = el('p', '', { role: 'alert' });
    const go = el('button', label, { type: 'submit' });
    const cancel = el('button', 'Cancel', { type: 'button' });
    let busy = false;
    let pending = null; // what is being done is done, if the dialog is closed meanwhile
    let finished = false;
    const clear = () => made.forEach((b) => (b.input.value = ''));
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      if (busy) return;
      const again = made.findIndex((b) => b.name === 'again');
      if (again > 0 && typed(made[again].input) !== typed(made[again - 1].input)) {
        said.textContent = 'The two are not the same.';
        return;
      }
      const values = Object.fromEntries(made.map((b) => [b.name, typed(b.input)]));
      busy = go.disabled = true;
      said.textContent = 'One moment…';
      try {
        finish({ done: await (pending = act(values)) });
      } catch (why) {
        said.textContent = String(why);
        clear();
        made[0].input.focus();
      } finally {
        busy = go.disabled = false;
      }
    });
    // answered from the buttons; the dialog's own close event (Esc) is the fallback. What was typed does not stay in the page
    const finish = (answer) => {
      if (finished) return;
      finished = true;
      clear();
      form.remove();
      resolve(answer);
      if (dialog.open) dialog.close();
    };
    const leave = async () => {
      const done = busy ? await pending.catch(() => null) : null;
      finish(done && { done });
    };
    cancel.addEventListener('click', leave);
    dialog.addEventListener('close', () => {
      if (form.isConnected) void leave();
    }, { once: true });
    form.append(el('h2', heading), ...text.map((t) => el('p', t)), ...made.map((b) => b.row), said, go, ' ', cancel);
    dialog.replaceChildren(form);
    dialog.showModal();
    made[0].input.focus();
  });
}

export const askLock = (dialog, title, act) =>
  ask(dialog, {
    heading: `Lock “${title}”`,
    text: [
      'Its text and fields are encrypted with a password. Its title and tags stay readable, and so do images it shows, which are notes of their own.',
      'A forgotten password cannot be recovered: the note is lost, even with the vault open. Backups and exports made before now still have the unlocked note.',
      'At least 8 characters. A few unrelated words are better: an exported note can be guessed at for as long as anyone likes.',
    ],
    boxes: [['Password', 'password'], ['Again', 'again']],
    label: 'Lock note',
    act,
  });

export const askChange = (dialog, title, act) =>
  ask(dialog, {
    heading: `Change the password of “${title}”`,
    text: ['Files already exported, and backups, still open with the old one.'],
    boxes: [['Password now', 'password'], ['New password', 'newPassword'], ['Again', 'again']],
    label: 'Change password',
    act,
  });

export const askKeyring = (dialog, name, act) =>
  ask(dialog, {
    heading: `A keyring: “${name}”`,
    text: [
      `Notes tagged “${name}” are encrypted with this keyring, and its password opens them all at once. Unlocking one unlocks them all; locking one locks them all.`,
      'A forgotten password cannot be recovered: every note in the keyring is lost, even with the vault open.',
      'At least 8 characters. A few unrelated words are better.',
    ],
    boxes: [['Password', 'password'], ['Again', 'again']],
    label: 'Make keyring',
    act,
  });

export const askRemove = (dialog, title, act) =>
  ask(dialog, {
    heading: `Take the lock off “${title}”`,
    text: ['It becomes an ordinary note: searches, scripts and exports see what it says.'],
    boxes: [['Password', 'password']],
    label: 'Remove lock',
    act,
  });

/**
 * The switch that opens and locks a note: on (in the theme's accent) is unlocked. `name` is what a screen reader says it does.
 * It is a button, so Enter in the password box presses it as before.
 */
const lockSwitch = (name, on, type = 'button') => {
  const b = el('button', '', { type, className: 'lock-switch', role: 'switch', title: name });
  b.setAttribute('aria-label', name);
  b.setAttribute('aria-checked', String(on));
  return b;
};

/** What stands in the place of a locked note's text. `unlock(password)` opens it, or throws why not. */
export function buildUnlock(unlock) {
  const form = el('form', '', { className: 'note-locked' });
  const { input, row } = passwordBox('Password', 'note-password');
  const go = lockSwitch('Unlock', false, 'submit');
  const said = el('p', '', { role: 'alert' });
  row.append(' ', go);
  form.append(el('p', 'This note is locked.'), row, said);
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    if (go.disabled || !input.value) return;
    const password = typed(input);
    go.disabled = true;
    go.setAttribute('aria-checked', 'true'); // slides over while it is tried, and back if it is refused
    said.textContent = 'Unlocking…';
    try {
      await unlock(password);
      said.textContent = '';
    } catch (why) {
      said.textContent = String(why);
      go.setAttribute('aria-checked', 'false');
    }
    input.value = '';
    go.disabled = false;
    if (form.isConnected) input.focus();
  });
  return form;
}

/**
 * What stands in a page in the place of an image of a keyring that is locked: its name, the keyring's, and the box to unlock
 * the keyring there. `unlock(password)` opens it, or throws why not; the page is then drawn again, with the image.
 */
export function buildInlineUnlock({ title, keyring, unlock }) {
  const form = el('form', '', { className: 'note-locked-inline' });
  const head = el('p', '', { className: 'note-locked-inline-head' });
  head.append(el('span', title, { className: 'note-locked-inline-title' }));
  if (keyring) {
    const badge = el('span', '', { className: 'note-locked-inline-ring', title: `Locked with the keyring “${keyring}”` });
    badge.append(el('span', '', { className: 'ph ph-keyhole', ariaHidden: 'true' }), keyring);
    head.append(badge);
  }
  const input = el('input', '', { type: 'password', autocomplete: 'off', required: true });
  input.setAttribute('aria-label', keyring ? `Password of the keyring “${keyring}”` : `Password of “${title}”`);
  const go = lockSwitch('Unlock', false, 'submit');
  const row = el('p', '', { className: 'note-locked-inline-row' });
  row.append(input, go);
  const said = el('p', '', { role: 'alert', className: 'note-locked-inline-said' });
  form.append(head, row, said);
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    if (go.disabled || !input.value) return;
    const password = typed(input);
    go.disabled = true;
    go.setAttribute('aria-checked', 'true');
    said.textContent = '';
    try {
      await unlock(password);
    } catch (why) {
      said.textContent = String(why);
      go.setAttribute('aria-checked', 'false');
      input.value = '';
      go.disabled = false;
      if (form.isConnected) input.focus();
    }
  });
  return form;
}

/** The bar over a note that is open. */
export function buildOpenBar(onLock) {
  const bar = el('p', 'Unlocked ', { className: 'note-open' });
  const lock = lockSwitch('Lock now', true);
  lock.addEventListener('click', () => {
    lock.setAttribute('aria-checked', 'false');
    onLock();
  });
  bar.append(lock);
  return bar;
}

/** Draw an open note as an export shows it, and have that kept, encrypted, with the note. */
export async function keepDrawn(call, noteId) {
  const drawn = await call('lock_draw', { noteId });
  const made = await pageOf(drawn.html, null, await realSetters());
  return call('lock_keep_page', { noteId, revision: drawn.revision, html: made.html, text: made.text, images: made.images });
}
