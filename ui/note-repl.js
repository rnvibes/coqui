// A REPL note on the note page: its text is the log, and the box under it runs an input (see repl_note.rs). What was run is
// kept here, by note, so the up arrow still finds it after the page repaints; a chat the REPL started is followed in a notice
// above the box until it answers.

import { buildReplComposer } from './repl-composer.js';

/**
 * Values given one after another are one block on the page, as a terminal shows them, not a box each: a `<pre>` right
 * after another `<pre>` of the same kind is added to it, a line apart, and so is a quote after a quote. The log keeps a
 * block each (see repl_note.rs), so this is only how the page draws it.
 */
export function mergeRuns(bodyEl) {
  if (!bodyEl) return;
  // an input is a line of its own, after its prompt mark: it is never run together, with another input or with a value
  const inner = (n) => n.querySelector(':scope > code')?.className ?? '';
  const same = (a, b) => a.tagName === b.tagName && a.className === b.className && inner(a) === inner(b) && !inner(a).includes('language-rana-in');
  let prev = null;
  for (const node of [...bodyEl.childNodes]) {
    if (node.nodeType === Node.TEXT_NODE && !node.textContent.trim()) continue; // the space between blocks
    if (node.nodeType !== Node.ELEMENT_NODE || !['PRE', 'BLOCKQUOTE'].includes(node.tagName)) {
      prev = null;
      continue;
    }
    if (!prev || !same(prev, node)) {
      prev = node;
      continue;
    }
    if (node.tagName === 'PRE') {
      const into = prev.querySelector(':scope > code') ?? prev;
      const from = node.querySelector(':scope > code') ?? node;
      if (!into.textContent.endsWith('\n')) into.append('\n');
      into.append(...from.childNodes);
    } else {
      prev.append(...node.childNodes);
    }
    node.remove();
  }
}

export function createNoteRepl({ note, getMode, stage, viewEl, footerEl, call, enqueue, save, syncFromEditor, applySaved, paintView, paintModeline, refreshSidebar, setMessage, showLoaded, syncWorking }) {
  // A REPL note: its text is the log, and the box under it runs an input (see repl_note.rs). What was run is kept here,
  // by note, so the up arrow still finds it after the page repaints. `lastTitle` is the note that was open before.
  const isReplNote = () => note.content_type === 'vnd.note-repl';
  const replHistory = new Map();
  const replNames = new Map(); // what each session defined, for Tab
  const replLoaded = new Set(); // the sessions whose history and names have been read from the vault
  const replCleared = new Map(); // how many of the page's blocks Ctrl-L put out of sight, by session
  let activeReplComposer = null;
  let lastTitle = null;

  function paintReplComposer() {
    activeReplComposer?.destroy();
    activeReplComposer = null;
    footerEl.querySelector('.repl-composer')?.remove();
    const isRepl = getMode() === 'view' && !stage.current && isReplNote();
    viewEl.classList.toggle('repl-note', isRepl);
    if (!isRepl) return;
    const body = viewEl.querySelector('.note-body');
    mergeRuns(body);
    // Ctrl-L: what was on the screen stays in the log, out of sight, as a terminal's clear leaves its scrollback
    [...(body?.children ?? [])].slice(0, replCleared.get(note.id) ?? 0).forEach((n) => n.classList.add('repl-cleared'));
    if (!replHistory.has(note.id)) replHistory.set(note.id, []);
    if (!replNames.has(note.id)) replNames.set(note.id, []);
    const id = note.id;
    activeReplComposer = buildReplComposer({
      getPrompt: () => call('repl_prompt', { id, lastNote: lastTitle }),
      history: replHistory.get(id),
      names: replNames.get(id),
      onSubmit: (text) => enqueue(() => runRepl(text)),
      onClear: () => {
        replCleared.set(id, body?.children.length ?? 0);
        [...(body?.children ?? [])].forEach((n) => n.classList.add('repl-cleared'));
        viewEl.scrollTop = 0;
      },
    });
    footerEl.append(activeReplComposer.el);
    // the history is every session's inputs, read from their logs once; then this page adds to it as it runs
    if (!replLoaded.has(id)) {
      replLoaded.add(id);
      void readSession(id, { history: true });
    }
    showChatNotice(); // a chat still going on is said again when the page is drawn again
  }

  // The chat this REPL started last, while it goes on: its notice stays above the prompt, follows what the model is doing,
  // and goes when the chat answers, which the backend has by then added to the log (see chat_jobs.rs).
  let replChat = null; // { handle, title, replNoteId, status, pieces, thought, startedAt }
  let replChatTimer = null;
  const CHAT_WORDS = { queued: 'waiting for the model', thinking: 'thinking…', responding: 'answering…' };
  /** The chat is over (or there is none): stop counting seconds. */
  function endChat() {
    replChat = null;
    syncWorking();
    clearInterval(replChatTimer);
    replChatTimer = null;
  }
  function showChatNotice() {
    if (!replChat || !activeReplComposer || replChat.replNoteId !== note.id) return;
    // a question asked in a chat that goes on says so, and so does a new chat made because the last was nearly full
    const which = replChat.rolledOver ? ' (new: the last was nearly full)' : replChat.reused ? ' (same conversation)' : '';
    // a model can think for minutes: how many pieces it has given (about a token each) and for how long shows it is working
    const pieces = replChat.pieces ? `, ${replChat.pieces} tokens` : '';
    const seconds = Math.max(0, Math.round((Date.now() - replChat.startedAt) / 1000));
    // while it thinks, the end of the thought is shown: the thoughts are the wait, and are kept only if the chat says so
    const thought = replChat.status === 'thinking' && replChat.thought ? ` — ${replChat.thought}` : '';
    activeReplComposer.notice(`chat "${replChat.title}"${which}: ${CHAT_WORDS[replChat.status] || replChat.status}${pieces} (${seconds} s)${thought}`, { stay: true });
    // and the seconds go on while nothing else is said (the model reading its prompt, or waiting its turn)
    if (!replChatTimer) replChatTimer = setInterval(showChatNotice, 1000);
  }

  /** What the backend says of a chat a REPL started. */
  async function onReplChat({ handle, replNoteId, status, text }) {
    if (!replChat || replChat.handle !== handle) return;
    if (status === 'done') {
      endChat();
      if (!isReplNote() || note.id !== replNoteId || getMode() !== 'view') {
        activeReplComposer?.clearNotice();
        return;
      }
      // the answer is in the log now: read it, and draw the page again around what was being typed
      const typed = activeReplComposer?.value() ?? '';
      const fresh = await call('get_note', { id: note.id });
      if (fresh) {
        applySaved(fresh);
        await paintView();
        paintModeline();
        viewEl.scrollTop = viewEl.scrollHeight;
        activeReplComposer?.setValue(typed);
        activeReplComposer?.focus();
      }
      activeReplComposer?.clearNotice();
    } else if (status === 'not-found' || status === 'error') {
      const title = replChat.title;
      endChat();
      activeReplComposer?.error(`chat "${title}": ${status === 'not-found' ? 'the model was not found: ' : ''}${text}`);
    } else if (status === 'cancelled') {
      endChat();
      activeReplComposer?.clearNotice();
    } else if (status === 'thought') {
      replChat.thought = text;
      showChatNotice();
    } else {
      replChat.status = status;
      if (text) replChat.pieces = Number(text) || 0;
      showChatNotice();
    }
  }

  // anywhere on a REPL note's page is the input, as in a terminal (but not a link, or text being selected)
  viewEl.addEventListener('click', (e) => {
    if (!viewEl.classList.contains('repl-note') || !activeReplComposer) return;
    if (e.target.closest('a, button, input, textarea, summary') || !window.getSelection()?.isCollapsed) return;
    activeReplComposer.focus();
  });

  /** What the box needs from the vault: the inputs of every session (once), and the names this one has defined. */
  async function readSession(id, { history = false } = {}) {
    try {
      const s = await call('repl_session', { id });
      if (history) {
        replHistory.get(id)?.splice(0, Infinity, ...s.history);
        if (note.id === id) activeReplComposer?.setHistory(s.history);
      }
      replNames.get(id)?.splice(0, Infinity, ...s.names);
    } catch {
      // without it the box still runs inputs: Up and Tab just know less
    }
  }

  /** Run an input. Gives nothing when it worked, or the reason it did not (the box shows it and keeps the input). */
  async function runRepl(text) {
    syncFromEditor();
    if (!(await save())) return 'The note could not be saved first.';
    // (`save` leaves a REPL note that is only being viewed alone: its log is written by the backend, and a chat may have
    // added to it since the page last read it)
    let result;
    try {
      result = await call('repl_run', { id: note.id, input: text, lastNote: lastTitle });
    } catch (e) {
      return String(e);
    }
    applySaved(result.note);
    setMessage('');
    void readSession(note.id); // what it defined is there for Tab
    await paintView();
    paintModeline();
    void refreshSidebar();
    viewEl.scrollTop = viewEl.scrollHeight;
    activeReplComposer?.focus();
    // something the REPL says that is not part of the log: a chat started, or what the model is doing
    if (result.chat) {
      // a chat that goes on keeps its notice up until it answers
      endChat();
      replChat = { handle: result.chat.handle, title: result.chat.title, reused: Boolean(result.chat.reused), rolledOver: Boolean(result.chat.rolled_over), replNoteId: note.id, status: 'queued', pieces: 0, startedAt: Date.now() };
      syncWorking();
      showChatNotice();
    } else if (result.notice) {
      activeReplComposer?.notice(result.notice);
    }
    return null;
  }

  /** `:repl`: a new REPL note, made from the template `@:/template/repl`. */
  async function openRepl() {
    syncFromEditor();
    if (!(await save())) return;
    let created;
    try {
      created = await call('new_from_template', { template: '@:/template/repl', title: '' });
    } catch (e) {
      return setMessage(`Could not make a REPL: ${e}`);
    }
    await showLoaded(created);
    void refreshSidebar();
    activeReplComposer?.focus();
  }

  return {
    isReplNote,
    paintReplComposer,
    openRepl,
    onReplChat,
    /** Whether a chat this REPL started is still going on. */
    busy: () => Boolean(replChat),
    /** The note that was open before, which the REPL's `*last-note*` is. */
    setLastTitle: (title) => {
      lastTitle = title;
    },
    dispose() {
      endChat();
      activeReplComposer?.destroy();
    },
  };
}
