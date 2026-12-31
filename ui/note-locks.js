// Notes locked with a password, on the note page: opened one by one, and locked again by hand, after a while with nothing
// done, or with the vault. What is locked is decided by the backend (locked.rs); this asks for it and shows what it gives.

import { askChange, askLock, askRemove, keepDrawn } from './locked.js';

const LOCKABLE = ['text/vnd.coqui', 'text/markdown', 'text/plain']; // as locked.rs has them, which has the last word
export const KEYRING = 'vnd.note-keyring';

/** Whether a note's page is kept with it for exports: not a keyring's, nor a member's, which an export cannot open. */
export const keepsPage = (n) => !n.keyring && n.content_type !== KEYRING && !n.media;

export function createNoteLocks({ note, getEverSaved, getBase, dialogEl, bodyEl, call, enqueue, save, syncFromEditor, putOnPage, showInView, cancelPaint, refreshSidebar, setMessage, settleOther = async () => true, changed = () => {}, pane = null }) {
  // Opened one by one, and locked again by hand, after a while with nothing done, or with the vault.
  const IDLE = 10 * 60 * 1000;
  const openIds = new Set();
  let lastUsed = Date.now();
  const onUse = () => {
    lastUsed = Date.now();
    pane?.used();
  };
  const USES = ['keydown', 'pointerdown', 'wheel'];
  for (const name of USES) document.addEventListener(name, onUse, { capture: true, passive: true });
  const opened = (id) => {
    openIds.add(id);
    pane?.opened(id); // the first pane locks what is left open, in both
  };
  const idleTimer = pane ? 0 : setInterval(() => {
    if (openIds.size && Date.now() - lastUsed > IDLE) {
      onUse(); // asked for once
      enqueue(lockAll);
    }
  }, 15000);

  let drawing = Promise.resolve();
  /** Keep the drawn page of an open note with it, for exports. Not waited for by a save; locking waits for it. */
  function draw(id) {
    drawing = drawing
      .then(() => keepDrawn(call, id))
      .catch((e) => {
        console.error('a locked note could not be drawn', e); // its export says it has not been
      });
    return drawing;
  }

  /** Show the note again as the vault now has it, with nothing of what it was left in the page. */
  async function showLock(n) {
    if (n.lock === 'open') opened(n.id);
    else openIds.delete(n.id);
    cancelPaint();
    bodyEl.replaceChildren();
    putOnPage(n, { saved: true });
    await showInView();
    changed();
  }

  async function openLocked(password) {
    const n = await call('lock_open', { noteId: note.id, password });
    if (n.id !== note.id) return void opened(n.id); // another note was gone to meanwhile
    await showLock(n);
    if (keepsPage(n)) draw(n.id);
  }

  /** `:lock-now`: lock the note on the page again. */
  async function lockNow() {
    if (note.lock !== 'open') return setMessage('This note is not an unlocked one.');
    if (!(await save())) return;
    if (!(await settleOther())) return setMessage('Not locked: the note in the other pane could not be saved.');
    await drawing;
    await call('lock_close', { noteId: note.id });
    await showLock(await call('get_note', { id: note.id }));
  }

  async function lockAll() {
    if (note.lock === 'open' && !(await save())) return; // it cannot be saved: what was written is not thrown away
    if (!(await settleOther())) return;
    await drawing;
    await call('lock_close', { noteId: null });
    openIds.clear();
    if (dialogEl.open) dialogEl.close();
    changed();
    if (note.lock === 'open') {
      await showLock(await call('get_note', { id: note.id }));
      setMessage('Locked: nothing was done for a while.');
    }
  }

  /** `:lock-note`, File ▸ Lock Note: lock it with a new password, or an unlocked one again. */
  async function lockNote() {
    if (dialogEl.open) return;
    if (note.lock === 'open') return lockNow();
    if (note.lock === 'locked') return setMessage('This note is locked.');
    syncFromEditor();
    if (!(await save())) return;
    if (!getEverSaved()) return setMessage('There is nothing to lock.');
    const { id } = note;
    const made = await askLock(dialogEl, note.title, ({ password }) => call('lock_note', { noteId: id, base: getBase().revision, password }));
    if (!made) return;
    await showLock(made.done);
    await draw(id);
    void refreshSidebar();
    setMessage('Locked. It is open until you lock it, or for ten minutes with nothing done.');
  }

  async function changeNotePassword() {
    if (dialogEl.open) return;
    if (!note.lock) return setMessage('This note has no password.');
    if (note.lock === 'open' && !(await save())) return;
    await drawing;
    const { id } = note;
    const made = await askChange(dialogEl, note.title, ({ password, newPassword }) => call('lock_change', { noteId: id, password, newPassword }));
    if (!made) return;
    await showLock(made.done);
    setMessage('The password was changed.');
  }

  /** What the menu in the note's header offers, as the note is now. */
  function noteMenuItems() {
    // a keyring's password is its own; a member has none, and leaves by losing its tag (design/KEYRING.design.md)
    if (note.content_type === KEYRING) {
      const change = ['Change Keyring Password…', 'password', () => enqueue(changeNotePassword)];
      return note.lock === 'open' ? [['Lock Keyring', 'lock', () => enqueue(lockNow)], change] : [change];
    }
    if (note.keyring) return note.lock === 'open' ? [[`Lock Keyring “${note.keyring}”`, 'lock', () => enqueue(lockNow)]] : [];
    if (note.lock) {
      return [
        ['Change Password…', 'password', () => enqueue(changeNotePassword)],
        ['Remove Lock…', 'lock-open', () => enqueue(removeLock)],
      ];
    }
    const lockable = getEverSaved() && (note.media || LOCKABLE.includes(note.content_type)) && !note.title.startsWith('@:/');
    return lockable ? [['Encrypt Note…', 'lock', () => enqueue(lockNote)]] : [];
  }

  async function removeLock() {
    if (dialogEl.open) return;
    if (!note.lock) return setMessage('This note is not locked.');
    if (note.lock === 'open' && !(await save())) return;
    await drawing;
    const { id } = note;
    const made = await askRemove(dialogEl, note.title, ({ password }) => call('lock_remove', { noteId: id, password }));
    if (!made) return;
    await showLock(made.done);
    setMessage('The lock was taken off.');
  }

  return {
    draw,
    /** The drawing of open notes going on now, which locking and exporting wait for. */
    drawn: () => drawing,
    /** The note on the page was opened. */
    opened,
    /** Something was done in the other pane. */
    used: onUse,
    openLocked,
    lockNow,
    lockNote,
    changeNotePassword,
    removeLock,
    noteMenuItems,
    dispose() {
      clearInterval(idleTimer);
      for (const name of USES) document.removeEventListener(name, onUse, { capture: true });
    },
  };
}
