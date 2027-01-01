// Writing on at the cursor (Cmd+Shift+Enter): the model reads the note up to the cursor and says one more sentence, which is
// put there. Pressed again, it goes on. What is after the cursor is not sent. See src-tauri/src/llm/write_on.rs.
//
// The sentence types itself out as it comes. Until it is whole it is only drawn, and is no part of the note's text: so it is
// put in, saved and undone as one, and there is nothing to take out when it is given up.

import { EditorSelection, Prec, StateEffect, StateField, Transaction } from '@codemirror/state';
import { Decoration, EditorView, WidgetType } from '@codemirror/view';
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

const FRAME_MS = 16;

/**
 * How many more characters to type when `behind` have come and are not typed yet: one by one when they come slowly, and faster
 * the more there are, so that it is never far behind the model.
 */
export const typedNext = (behind) => Math.ceil(behind / 10);

/** The end of `text` at `n`, or after a character of two halves that `n` would cut. */
export const whole = (text, n) => (/[\uD800-\uDBFF]/.test(text[n - 1] ?? '') ? n + 1 : n);

class Typed extends WidgetType {
  constructor(text) { super(); this.text = text; }
  eq(other) { return other.text === this.text; }
  toDOM() {
    const span = document.createElement('span');
    span.className = 'write-on';
    span.textContent = this.text;
    return span;
  }
  updateDOM(span) { span.textContent = this.text; return true; }
}

/** Where a sentence is waited for (`at`, which stays when what is after it changes) and what is typed of it; null when none is, or what is before it changed. */
const waiting = StateEffect.define();
const waitingAt = StateField.define({
  create: () => null,
  update(now, tr) {
    for (const e of tr.effects) if (e.is(waiting)) return e.value;
    if (now === null || !tr.docChanged) return now;
    let before = false;
    tr.changes.iterChangedRanges((from) => { before ||= from < now.at; });
    return before ? null : now;
  },
  // (before the cursor, which so goes along with it)
  provide: (field) => EditorView.decorations.from(field, (now) => (now?.typed
    ? Decoration.set(Decoration.widget({ widget: new Typed(now.typed), side: -1 }).range(now.at))
    : Decoration.none)),
});

/**
 * `ask(before, onText)` gives `{ text, done }`, and `onText` what there is of the text each time there is more; `stop()` has
 * the sentence being written, or the reply that waits, given up. `say(text, { sticky })` shows a message, and '' takes it
 * away; `fail(text)` shows what went wrong.
 */
export function createWriteOn({ ask, stop, say, fail }) {
  let current = null; // the press being answered: its view, the text there is, how much is typed, and whether it is all
  let used = false; // whether the model may be holding a reply

  async function go(view, onChar = false) {
    if (current) return;
    const at = placeOf(view.state, onChar);
    const before = view.state.sliceDoc(0, at);
    if (!before.trim()) return void fail('Write something first: the model goes on from what is before the cursor.');
    const { anchor, head } = view.state.selection.main;
    const mine = { view, anchor, head, text: '', typed: 0, all: false, timer: 0 };
    current = mine;
    used = true;
    view.dispatch({ effects: waiting.of({ at, typed: '' }) });
    fail('');
    say('Writing…', { sticky: true });
    const more = (text) => {
      if (current !== mine || mine.all) return;
      if (!mine.text && text) say('');
      mine.text = text;
      if (!mine.timer) type(mine);
    };
    try {
      const { text } = await ask(before, more);
      more(text);
      mine.all = true;
      if (current === mine && !mine.timer) put();
    } catch (e) {
      if (current !== mine) return;
      end();
      fail(`Could not write on: ${e}`);
    }
  }

  /** Type a little more of what has come, and go on until it is typed; then, if that is all of it, put it in. */
  function type(mine) {
    mine.timer = 0;
    if (current !== mine) return;
    // nobody sees it typed: a page out of sight has its timers slowed, and some want nothing to move
    const still = document.hidden || matchMedia('(prefers-reduced-motion: reduce)').matches;
    const { view, text } = mine;
    // (what comes is the whole of it each time, and may be a little shorter than before: marks that were closed)
    const behind = Math.max(0, text.length - mine.typed);
    mine.typed = still ? text.length : Math.min(text.length, whole(text, mine.typed + typedNext(behind)));
    const { at, typed } = view.state.field(waitingAt);
    const now = text.slice(0, mine.typed);
    if (now !== typed) view.dispatch({ effects: [
      waiting.of({ at, typed: now }),
      ...(stayed(mine) ? [EditorView.scrollIntoView(EditorSelection.cursor(at, 1))] : []),
    ] });
    if (mine.typed < text.length) mine.timer = setTimeout(type, FRAME_MS, mine);
    else if (mine.all) put();
  }

  const stayed = ({ view, anchor, head }) => {
    const now = view.state.selection.main;
    return now.anchor === anchor && now.head === head;
  };

  /** All of it has come: it is put in the note, typed out or not. */
  function put() {
    const mine = current;
    const { view, text } = mine;
    const { at } = view.state.field(waitingAt);
    const follow = stayed(mine);
    finish(mine);
    view.dispatch({
      ...insertion(view.state, at, text),
      effects: waiting.of(null),
      ...(follow ? { selection: { anchor: at + text.length }, scrollIntoView: true } : {}),
    });
  }

  function finish(mine) {
    clearTimeout(mine.timer);
    current = null;
    say('');
  }

  /** Nothing is put in, and what was typed of it goes. */
  function end() {
    const { view } = current;
    finish(current);
    if (view.state.field(waitingAt)) view.dispatch({ effects: waiting.of(null) });
  }

  /** The note is left, or the text before the place was changed: let go of the sentence and of the model. */
  function giveUp() {
    if (!used) return;
    used = false;
    if (current) end();
    void stop();
  }

  // the writer goes on, or leaves: a sentence that is all there and still being typed is put in first
  const putNow = () => { if (current?.all) put(); return false; };

  const extension = [
    waitingAt,
    Prec.highest(EditorView.domEventHandlers({ keydown: putNow, mousedown: putNow, blur: putNow })),
    EditorView.updateListener.of((u) => {
      if (!u.docChanged || !current || u.startState.field(waitingAt) === null || u.state.field(waitingAt) !== null) return;
      if (!u.transactions.some((tr) => tr.effects.some((e) => e.is(waiting)))) giveUp();
    }),
  ];
  return { extension, go, giveUp };
}
