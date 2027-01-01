// The cursor is the record button, in a chat's box and in a note edited as its page. Rest the pointer on it and it turns into a
// microphone; press that, and what you say is written there, a phrase at each pause, until it is pressed again.
// The sound and the words are the backend's (dictate.rs); this asks it for them and puts them where the cursor was.

import { EditorView, ViewPlugin, keymap } from '@codemirror/view';
import { EditorSelection, Prec } from '@codemirror/state';
import { isolateHistory } from '@codemirror/commands';
import { Vim, getCM } from '@replit/codemirror-vim';
import { el, icon } from './dom.js';
import { placeOf } from './write-on.js';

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

/**
 * `extension` goes in the editor. `allowed()` is whether it may listen now, `host` the element that says in `data-recording`
 * what it is doing, and `onChange` is told each time that changes.
 */
export function createDictation({ call, host, allowed, setMessage, onChange = () => {} }) {
  let view = null;
  let mic = null; // what is drawn at the cursor of `view`
  let now = null; // the dictation: { state, id, at, ended }, `at` being where the next words go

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

  function write(text) {
    const { at } = now;
    const { state } = view;
    const { main } = state.selection;
    const insert = (at > 0 && /\S/.test(state.sliceDoc(at - 1, at)) ? ' ' : '') + text;
    const end = at + insert.length;
    const along = main.empty && main.head === at; // you may be writing somewhere else meanwhile
    view.dispatch({
      changes: { from: at, insert: insert + (/\S/.test(state.sliceDoc(at, at + 1)) ? ' ' : '') },
      ...(along ? { selection: EditorSelection.cursor(end), scrollIntoView: true } : {}),
      annotations: isolateHistory.of('full'), // one undo takes back one phrase
    });
    now.at = end;
    mic.place();
  }

  async function record() {
    const mine = { state: 'starting', id: null, at: 0 };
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
        if (heard.text) write(heard.text);
        missed ||= heard.missed;
        if (mine.state === 'live' && !heard.done && outOfSight()) stop();
      }
      if (missed) setMessage('Some of what you said was not understood, and is left out.');
    } catch (e) {
      if (now !== mine) return;
      setMessage(String(e));
    }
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
      if (now) now.ended = mine;
    }
    return true;
  }

  /** The note is left: the microphone goes off, and words still to come are not written in whatever is there next. */
  function giveUp() {
    if (!now) return;
    const { id } = now;
    setState('idle');
    if (id) void call('dictation_cancel', { id });
  }

  /** The note is about to be saved and left: the last words are waited for. */
  async function finish() {
    if (stateNow() === 'starting') return giveUp();
    if (stateNow() === 'live') stop();
    await now?.ended;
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
      this.onKey = () => this.forget();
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
            x: (within(cursor.left + block / 2, Math.min(text.left, box.left), text.right) - box.left) / v.scaleX + v.scrollDOM.scrollLeft,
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
      giveUp();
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
      ViewPlugin.define((editor) => new Mic(editor)),
      Prec.highest(keymap.of([{ key: 'Mod-Shift-d', preventDefault: true, run: toggle }])),
    ],
    busy: () => now !== null,
    finish,
    giveUp,
  };
}
