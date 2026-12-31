// Writing on at the cursor (Cmd+Shift+Enter): the model reads the note up to the cursor and says one more sentence, which is
// put there. Pressed again, it goes on. What is after the cursor is not sent. See src-tauri/src/llm/write_on.rs.

import { StateEffect, StateField, Transaction } from '@codemirror/state';
import { EditorView } from '@codemirror/view';
import { isolateHistory } from '@codemirror/commands';

/**
 * Where the sentence goes: after what is selected, or else at the cursor, and in a word at the end of it. (In Vim's normal
 * mode the cursor is on a character and not before it: `onChar`.)
 */
export function placeOf(state, onChar = false) {
  const { main } = state.selection;
  if (!main.empty) return main.to;
  let at = main.head;
  const { from, to } = state.doc.lineAt(at);
  const solid = (n) => /\S/.test(state.sliceDoc(n, n + 1));
  if (onChar || (at > from && solid(at - 1))) while (at < to && solid(at)) at++;
  return at;
}

/** The change that puts `text` at `at`, apart from what follows it there. One undo takes it back, and nothing else. */
export function insertion(state, at, text) {
  const apart = /\S/.test(state.sliceDoc(at, at + 1)) && !/\s$/.test(text) ? ' ' : '';
  return {
    changes: { from: at, insert: text + apart },
    annotations: [isolateHistory.of('full'), Transaction.userEvent.of('input.complete')],
  };
}

/** The place a sentence is waited for, which stays when what is after it changes; null when none is, or what is before it changed. */
const waiting = StateEffect.define();
const waitingAt = StateField.define({
  create: () => null,
  update(at, tr) {
    for (const e of tr.effects) if (e.is(waiting)) return e.value;
    if (at === null || !tr.docChanged) return at;
    let before = false;
    tr.changes.iterChangedRanges((from) => { before ||= from < at; });
    return before ? null : at;
  },
});

/**
 * `ask(before)` gives `{ text, done }`; `stop()` has the sentence being written, or the reply that waits, given up.
 * `say(text, { sticky })` shows a message, and '' takes it away; `fail(text)` shows what went wrong.
 */
export function createWriteOn({ ask, stop, say, fail }) {
  let current = null; // the press being answered
  let used = false; // whether the model may be holding a reply

  async function go(view, onChar = false) {
    if (current) return;
    const at = placeOf(view.state, onChar);
    const before = view.state.sliceDoc(0, at);
    if (!before.trim()) return void fail('Write something first: the model goes on from what is before the cursor.');
    const mine = {};
    current = mine;
    used = true;
    const { anchor, head } = view.state.selection.main;
    view.dispatch({ effects: waiting.of(at) });
    fail('');
    say('Writing…', { sticky: true });
    try {
      const { text } = await ask(before);
      const place = view.state.field(waitingAt);
      if (current !== mine || place === null) return;
      const now = view.state.selection.main;
      const stayed = now.anchor === anchor && now.head === head;
      view.dispatch({
        ...insertion(view.state, place, text),
        effects: waiting.of(null),
        ...(stayed ? { selection: { anchor: place + text.length }, scrollIntoView: true } : {}),
      });
    } catch (e) {
      if (current === mine) fail(`Could not write on: ${e}`);
    } finally {
      if (current === mine) {
        current = null;
        say('');
        view.dispatch({ effects: waiting.of(null) });
      }
    }
  }

  /** The note is left, or the text before the place was changed: let go of the sentence and of the model. */
  function giveUp() {
    if (!used) return;
    used = false;
    if (current) say('');
    current = null;
    void stop();
  }

  const extension = [
    waitingAt,
    EditorView.updateListener.of((u) => {
      if (current && u.startState.field(waitingAt) !== null && u.state.field(waitingAt) === null && u.docChanged
        && !u.transactions.some((tr) => tr.effects.some((e) => e.is(waiting)))) giveUp();
    }),
  ];
  return { extension, go, giveUp };
}
