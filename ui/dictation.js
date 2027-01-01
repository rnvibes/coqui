// The record button of a chat's box: what you say is written in the box, a phrase at each pause, and is not sent.
// The sound and the words are the backend's (dictate.rs); this asks it for them and puts them where the cursor was.

import { EditorView } from '@codemirror/view';
import { EditorSelection } from '@codemirror/state';
import { isolateHistory } from '@codemirror/commands';
import { Vim, getCM } from '@replit/codemirror-vim';
import { el, icon } from './dom.js';

const SAYS = {
  idle: ['microphone', 'Record: what you say is written in the box'],
  starting: ['microphone', 'Turning the microphone on…'],
  live: ['stop', 'Stop recording'],
  finishing: ['stop', 'Writing the last of it…'],
};

/** `onChange` is told when it starts and when all of it is written: `busy()` says which. */
export function createDictation({ call, form, getView, onChange, setMessage }) {
  const button = el('button', '', { type: 'button', className: 'llm-record-btn' });
  let state = 'idle';
  let allowed = true;
  let gone = false;
  let id = null;
  let at = 0; // where the next words go; it moves with what is typed meanwhile

  function setState(next) {
    state = next;
    const [name, title] = SAYS[next];
    button.replaceChildren(icon(name));
    button.title = title;
    button.setAttribute('aria-label', next === 'live' ? 'Stop recording' : 'Record');
    button.setAttribute('aria-pressed', String(next === 'live'));
    button.disabled = !allowed || next === 'starting' || next === 'finishing';
    if (next === 'idle') delete form.dataset.recording;
    else form.dataset.recording = next;
    onChange();
  }

  // the chat was left for another note, or its vault for another: the page may keep the box, but nobody sees it listen
  const outOfSight = () => !form.getClientRects().length;

  function stop() {
    setState('finishing');
    void call('dictation_stop', { id });
  }

  /** The cursor's place; in Vim's normal mode it is on a letter, and the words go after that. */
  function cursor(view) {
    const head = view.state.selection.main.to;
    const vim = getCM(view)?.state.vim;
    return vim && !vim.insertMode ? Math.min(head + 1, view.state.doc.lineAt(head).to) : head;
  }

  function write(text) {
    const view = getView();
    const { doc } = view.state;
    const [before, after] = [doc.sliceString(at - 1, at), doc.sliceString(at, at + 1)];
    const insert = (/\S/.test(before) ? ' ' : '') + text;
    const end = at + insert.length;
    view.dispatch({
      changes: { from: at, insert: insert + (/\S/.test(after) ? ' ' : '') },
      effects: EditorView.scrollIntoView(end),
      annotations: isolateHistory.of('full'), // one undo takes back one phrase
    });
    at = end;
  }

  async function record() {
    setMessage('');
    setState('starting');
    let missed = false;
    try {
      id = await call('dictation_start');
      if (gone) return void call('dictation_cancel', { id });
      at = cursor(getView());
      setState('live');
      for (let heard = {}; !heard.done; ) {
        heard = await call('dictation_next', { id });
        if (gone) return;
        if (heard.text) write(heard.text);
        missed ||= heard.missed;
        if (state === 'live' && !heard.done && outOfSight()) stop();
      }
      if (missed) setMessage('Some of what you said was not understood, and is left out.');
    } catch (e) {
      if (gone) return;
      setMessage(String(e));
    }
    const listened = state !== 'starting';
    id = null;
    setState('idle');
    if (outOfSight()) return; // the cursor is wanted elsewhere
    const view = getView();
    if (listened) {
      view.dispatch({ selection: EditorSelection.cursor(at), scrollIntoView: true });
      const cm = getCM(view);
      if (cm?.state.vim && !cm.state.vim.insertMode) {
        Vim.handleKey(cm, 'i', 'user');
        view.dispatch({ selection: EditorSelection.cursor(at) }); // past the last letter, where normal mode cannot be
      }
    }
    view.focus();
  }

  button.addEventListener('click', () => {
    if (state === 'idle') void record();
    else stop();
  });
  setState('idle');

  return {
    button,
    busy: () => state !== 'idle',
    /** Not while an answer is written: the box is made anew when it ends. */
    allow(yes) {
      allowed = yes;
      button.disabled = !allowed || state === 'starting' || state === 'finishing';
    },
    /** For the editor: what is typed while you talk moves the place of the next words. */
    follow: EditorView.updateListener.of((u) => {
      if (u.docChanged) at = u.changes.mapPos(Math.min(at, u.startState.doc.length), 1);
    }),
    destroy() {
      gone = true;
      if (id) void call('dictation_cancel', { id });
    },
  };
}
