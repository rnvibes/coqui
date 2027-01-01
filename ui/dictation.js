// The cursor is the record button, in a chat's box and in a note edited as its page. Rest the pointer on it and it turns into a
// microphone; press that, and what you say types itself there as you say it, until it is pressed again.
//
// A phrase is only drawn until it ends, at a pause: it is heard better the more there is of it, and the words change. So it is
// put in, saved and undone as one. What the model may still hear as something else is faint.
//
// The sound and the words are the backend's (dictate.rs); this asks it for them and puts them where the cursor was.

import { Decoration, EditorView, ViewPlugin, WidgetType, keymap } from '@codemirror/view';
import { EditorSelection, Prec, StateEffect, StateField } from '@codemirror/state';
import { isolateHistory } from '@codemirror/commands';
import { Vim, getCM } from '@replit/codemirror-vim';
import { el, icon } from './dom.js';
import { placeOf, typedNext, whole } from './write-on.js';

const SAYS = {
  idle: ['microphone', 'Speak: what you say is written here (Cmd+Shift+D)'],
  starting: ['microphone', 'Turning the microphone on…'],
  live: ['stop', 'Stop listening (Cmd+Shift+D)'],
  finishing: ['stop', 'Writing the last of it…'],
};

const REST_MS = 150; // the pointer passing over the cursor does nothing
const REACH = 5; // px to each side of the cursor that count as on it
const AWAY = 14; // px from it that count as having left it; the microphone is 11 from its middle to its edge
const DRAG = 4; // px the pointer moves before a press is a selection
const ASIDE = 14; // px after the cursor while it listens, so as not to cover the word just said
const FRAME_MS = 16;

class Said extends WidgetType {
  constructor(text, settled) { super(); this.text = text; this.settled = settled; }
  eq(other) { return other.text === this.text && other.settled === this.settled; }
  toDOM() {
    const span = el('span', '', { className: 'dictated' });
    span.append(el('span'), el('span', '', { className: 'dictated-faint' }));
    this.updateDOM(span);
    return span;
  }
  updateDOM(span) {
    span.firstChild.textContent = this.text.slice(0, this.settled);
    span.lastChild.textContent = this.text.slice(this.settled);
    return true;
  }
}

/** What is drawn of the phrase being said: `{ at, text, settled }`, or null. */
const drawing = StateEffect.define();
const drawn = StateField.define({
  create: () => null,
  update(now, tr) {
    for (const e of tr.effects) if (e.is(drawing)) return e.value;
    return now && tr.docChanged ? { ...now, at: tr.changes.mapPos(now.at, 1) } : now;
  },
  // (before the cursor, which so goes along with it)
  provide: (field) => EditorView.decorations.from(field, (now) => (now?.text
    ? Decoration.set(Decoration.widget({ widget: new Said(now.text, now.settled), side: -1 }).range(now.at))
    : Decoration.none)),
});

/**
 * `extension` goes in the editor. `allowed()` is whether it may listen now, `host` the element that says in `data-recording`
 * what it is doing, and `onChange` is told each time that changes.
 */
export function createDictation({ call, host, allowed, setMessage, onChange = () => {} }) {
  let view = null;
  let mic = null; // what is drawn at the cursor of `view`
  // the dictation: `at` is where the next words go; `goal` the phrase to type there, `typed` how much of it is, and `ended` the
  // same as Rana once the phrase is over
  let now = null; // { state, id, at, done, goal: { text, settled }, typed, ended, timer }

  const stateNow = () => now?.state ?? 'idle';
  function setState(state) {
    if (now) now.state = state;
    if (state === 'idle') now = null;
    if (now) host.dataset.recording = state;
    else delete host.dataset.recording;
    if (!now) mic?.forget(); // a cursor again, though the pointer is still on it
    mic?.paint();
    onChange();
  }

  const ready = () => allowed() && view.state.facet(EditorView.editable) && !view.dom.classList.contains('cm-scheme-mode');
  // the chat was left for another note, or its vault for another: the page may keep the box, but nobody sees it listen
  const outOfSight = () => !view.dom.getClientRects().length;

  /** The cursor to where the words go, and Vim to where they can be typed after: normal mode cannot be past the last letter. */
  function putCursor() {
    const { at } = now;
    const cm = getCM(view);
    if (cm?.state.vim && !cm.state.vim.insertMode) {
      if (cm.state.vim.visualMode) Vim.handleKey(cm, '<Esc>', 'user');
      Vim.handleKey(cm, 'i', 'user');
    }
    view.dispatch({ selection: EditorSelection.cursor(at), scrollIntoView: true });
  }

  const apart = () => (now.at > 0 && /\S/.test(view.state.sliceDoc(now.at - 1, now.at)) ? ' ' : '');

  /** What was heard: phrases that ended, and what there is of the next. */
  function hear({ text, said, draft }) {
    if (text) {
      put();
      now.ended = text;
      aim(said, said.length);
    }
    if (draft) {
      put();
      const { settled, faint } = draft;
      aim([settled, faint].filter(Boolean).join(' '), settled.length);
    } else if (!text && !now.ended) aim('', 0);
  }

  function aim(text, settled) {
    now.goal = { text, settled };
    if (!now.timer) type(now);
  }

  /** Type a little more of the phrase, and go on until it is typed; then, if it is over, put it in. */
  function type(mine) {
    mine.timer = 0;
    if (now !== mine) return;
    const still = document.hidden || matchMedia('(prefers-reduced-motion: reduce)').matches;
    const { text, settled } = mine.goal;
    const behind = Math.max(0, text.length - mine.typed);
    mine.typed = still ? text.length : Math.min(text.length, whole(text, mine.typed + typedNext(behind)));
    const lead = text ? apart() : '';
    const next = { at: mine.at, text: lead + text.slice(0, mine.typed), settled: lead.length + settled };
    const last = view.state.field(drawn);
    if (next.text !== (last?.text ?? '') || next.settled !== last?.settled) {
      const { main } = view.state.selection;
      const along = main.empty && main.head === mine.at;
      view.dispatch({ effects: [drawing.of(next), ...(along ? [EditorView.scrollIntoView(EditorSelection.cursor(mine.at, 1))] : [])] });
      mic.place();
    }
    if (mine.typed < text.length) mine.timer = setTimeout(type, FRAME_MS, mine);
    else if (mine.ended) put();
  }

  /** The phrase that is over goes into the text, typed out or not. */
  function put() {
    if (!now?.ended) return;
    const text = now.ended;
    clearTimeout(now.timer);
    Object.assign(now, { ended: null, goal: { text: '', settled: 0 }, typed: 0, timer: 0 });
    write(text);
  }

  function write(text) {
    const { at } = now;
    const { state } = view;
    const { main } = state.selection;
    const insert = apart() + text;
    const end = at + insert.length;
    const along = main.empty && main.head === at; // you may be writing somewhere else meanwhile
    view.dispatch({
      changes: { from: at, insert: insert + (/\S/.test(state.sliceDoc(at, at + 1)) ? ' ' : '') },
      ...(along ? { selection: EditorSelection.cursor(end), scrollIntoView: true } : {}),
      effects: drawing.of(null),
      annotations: isolateHistory.of('full'), // one undo takes back one phrase
    });
    now.at = end;
    mic.place();
  }

  async function record() {
    const mine = { state: 'starting', id: null, at: 0, done: null, goal: { text: '', settled: 0 }, typed: 0, ended: null, timer: 0 };
    now = mine;
    setMessage('');
    setState('starting');
    let missed = false;
    try {
      mine.id = await call('dictation_start');
      if (now !== mine) return void call('dictation_cancel', { id: mine.id });
      const vim = getCM(view)?.state.vim;
      mine.at = placeOf(view.state, Boolean(vim && !vim.insertMode && !vim.visualMode));
      putCursor();
      setState('live');
      for (let heard = {}; !heard.done; ) {
        heard = await call('dictation_next', { id: mine.id });
        if (now !== mine) return;
        hear(heard);
        if (heard.alarm) setMessage(heard.alarm);
        missed ||= heard.missed;
        if (mine.state === 'live' && !heard.done && outOfSight()) stop();
      }
      while (mine.ended) await new Promise((typed) => setTimeout(typed, FRAME_MS)); // the last of it is being typed
      if (now !== mine) return;
      if (missed) setMessage('Some of what you said was not understood, and is left out.');
    } catch (e) {
      if (now !== mine) return;
      setMessage(String(e));
    }
    put();
    if (view.state.field(drawn)) view.dispatch({ effects: drawing.of(null) });
    const seen = !outOfSight(); // or the cursor is wanted elsewhere
    if (seen && mine.state !== 'starting') putCursor();
    setState('idle');
    if (seen) view.focus();
  }

  function stop() {
    setState('finishing');
    void call('dictation_stop', { id: now.id });
  }

  /** Start, or stop. */
  function toggle() {
    if (stateNow() === 'live') stop();
    else if (!now && ready()) {
      const mine = record();
      if (now) now.done = mine;
    }
    return true;
  }

  /** The note is left: the microphone goes off, and words still to come are not written in whatever is there next. */
  function giveUp() {
    if (!now) return;
    const { id, timer } = now;
    clearTimeout(timer);
    setState('idle');
    if (view.state.field(drawn)) view.dispatch({ effects: drawing.of(null) });
    if (id) void call('dictation_cancel', { id });
  }

  /** The note is about to be saved and left: the last words are waited for. */
  async function finish() {
    if (stateNow() === 'starting') return giveUp();
    if (stateNow() === 'live') stop();
    await now?.done;
  }

  class Mic {
    constructor(editor) {
      view = editor;
      mic = this;
      this.view = editor;
      this.armed = false; // the pointer has left the cursor since it was put there: else a click to put it would show this
      this.over = false;
      this.timer = 0;
      this.button = el('button', '', { type: 'button', className: 'cm-mic', tabIndex: -1 });
      this.button.setAttribute('contenteditable', 'false');
      editor.scrollDOM.append(this.button);
      this.onMove = (e) => this.move(e);
      this.onLeave = () => this.leave();
      this.onKey = () => {
        put(); // you write on: a phrase that is over, and still being typed, goes in first
        this.forget();
      };
      editor.scrollDOM.addEventListener('mousemove', this.onMove);
      editor.scrollDOM.addEventListener('mouseleave', this.onLeave);
      editor.contentDOM.addEventListener('mousedown', this.onKey, true);
      editor.contentDOM.addEventListener('keydown', this.onKey, true);
      this.button.addEventListener('mousedown', (e) => this.press(e));
      this.button.addEventListener('click', () => {
        if (!this.dragged) toggle();
        this.dragged = false;
      });
      this.paint();
      this.place();
    }

    update(u) {
      if (u.docChanged && now) now.at = u.changes.mapPos(Math.min(now.at, u.startState.doc.length), 1);
      if ((u.docChanged || u.selectionSet) && !now) this.forget();
      if (u.docChanged || u.selectionSet || u.geometryChanged || u.viewportChanged) this.place();
    }

    /** Over the cursor, or while it listens where the next words go. It is not in the text, and moves nothing in it. */
    place() {
      this.view.requestMeasure({
        key: this,
        read: (v) => {
          const { main } = v.state.selection;
          const at = Math.min(now && now.state !== 'starting' ? now.at : main.head, v.state.doc.length);
          const cursor = v.coordsAtPos(at, 1) ?? v.coordsAtPos(at, -1);
          if (!cursor) return null;
          const box = v.scrollDOM.getBoundingClientRect();
          const text = v.contentDOM.getBoundingClientRect();
          // kept whole at the edges of the text
          const within = (n, low, high) => Math.max(low + 11, Math.min(n, high - 11));
          const block = v.dom.querySelector('.cm-fat-cursor.cm-cursor-primary')?.offsetWidth ?? 0;
          return {
            x: (within(cursor.left + (now ? ASIDE : block / 2), Math.min(text.left, box.left), text.right) - box.left) / v.scaleX + v.scrollDOM.scrollLeft,
            y: (within((cursor.top + cursor.bottom) / 2, text.top, text.bottom) - box.top) / v.scaleY + v.scrollDOM.scrollTop,
            high: cursor.bottom - cursor.top,
            block,
            here: main.empty && main.head === at,
          };
        },
        write: (at) => {
          this.at = at;
          this.button.hidden = !at;
          if (!at) return;
          this.button.style.left = `${at.x}px`;
          this.button.style.top = `${at.y}px`;
          this.button.style.setProperty('--cursor-high', at.high / 22);
          this.paint();
        },
      });
    }

    paint() {
      const state = stateNow();
      const shown = this.over || state !== 'idle';
      if (this.painted !== state) {
        this.painted = state;
        const [name, title] = SAYS[state];
        this.button.replaceChildren(icon(name));
        this.button.title = title;
        this.button.setAttribute('aria-label', state === 'live' ? 'Stop listening' : 'Speak');
        this.button.disabled = state === 'starting' || state === 'finishing';
        this.button.dataset.state = state;
      }
      this.button.classList.toggle('shown', shown);
      this.view.dom.classList.toggle('cm-cursor-is-mic', shown && Boolean(this.at?.here));
    }

    move(e) {
      if (now || !this.at) return;
      const box = this.button.getBoundingClientRect();
      const x = Math.abs(e.clientX - (box.left + box.right) / 2);
      const y = Math.abs(e.clientY - (box.top + box.bottom) / 2);
      if (Math.hypot(x, y) > AWAY + this.at.block / 2) {
        this.leave();
        this.armed = true;
        return;
      }
      const on = x <= REACH + this.at.block / 2 && y <= this.at.high / 2;
      if (!on) return void (this.over || this.wait(false));
      if (this.over || this.timer || !this.armed || e.buttons) return;
      this.wait(true);
    }

    wait(on) {
      clearTimeout(this.timer);
      this.timer = on ? setTimeout(() => {
        this.timer = 0;
        const { root, contentDOM, state } = this.view;
        // only a cursor that is drawn: of the editor being written in, with nothing selected
        this.over = !now && ready() && root.activeElement === contentDOM && state.selection.main.empty;
        this.paint();
      }, REST_MS) : 0;
    }

    leave() {
      this.wait(false);
      if (!this.over) return;
      this.over = false;
      this.paint();
    }

    forget() {
      this.armed = false;
      this.leave();
    }

    /** A press on it that becomes a drag is a selection from the cursor, as it would be without it. */
    press(e) {
      e.preventDefault(); // the editor keeps the keyboard
      this.dragged = false;
      if (now || e.button) return;
      const { view: v } = this;
      const from = v.state.selection.main.head;
      const drag = (m) => {
        if (!this.dragged && Math.hypot(m.clientX - e.clientX, m.clientY - e.clientY) < DRAG) return;
        this.dragged = true;
        v.dispatch({ selection: EditorSelection.range(from, v.posAtCoords({ x: m.clientX, y: m.clientY }, false)) });
      };
      document.addEventListener('mousemove', drag);
      document.addEventListener('mouseup', () => document.removeEventListener('mousemove', drag), { once: true });
    }

    destroy() {
      if (now) { // (the editor is going, and is not to be written in)
        const { id, timer } = now;
        clearTimeout(timer);
        now = null;
        if (id) void call('dictation_cancel', { id });
      }
      clearTimeout(this.timer);
      this.view.scrollDOM.removeEventListener('mousemove', this.onMove);
      this.view.scrollDOM.removeEventListener('mouseleave', this.onLeave);
      this.view.contentDOM.removeEventListener('mousedown', this.onKey, true);
      this.view.contentDOM.removeEventListener('keydown', this.onKey, true);
      this.button.remove();
      if (mic === this) mic = null;
    }
  }

  return {
    extension: [
      drawn,
      ViewPlugin.define((editor) => new Mic(editor)),
      Prec.highest(keymap.of([{ key: 'Mod-Shift-d', preventDefault: true, run: toggle }])),
    ],
    busy: () => now !== null,
    finish,
    giveUp,
  };
}
