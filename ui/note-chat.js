// A chat note on the note page: the box under it sends a post, the answer streams in as the model gives it, and the bar
// beside it is the chat's settings. One answer is written at a time; the page can be left while it is.

import { listen } from '@tauri-apps/api/event';
import { el } from './dom.js';
import { buildChatComposer } from './chat-composer.js';
import { createChatStream } from './chat-stream.js';

const CHAT_TEMPLATE = '@:/template/chat';

export function createNoteChat({ note, getMode, getEverSaved, stage, viewEl, bodyEl, footerEl, chatSide, chatHeader, call, enqueue, save, syncFromEditor, decorate, applySaved, paintView, paintModeline, prepareModel, refreshSidebar, setMessage, replBusy }) {
  const isLlmNote = () => note.content_type === 'vnd.note-chat';
  let activeChatComposer = null;

  // a chat, and the template new ones begin with, have a bar of settings and a header
  const hasChatSide = () => getMode() === 'view' && !stage.current && getEverSaved() && (isLlmNote() || note.title === CHAT_TEMPLATE);
  const paintChatSide = () => chatSide.paint(hasChatSide() ? note.id : null);
  const paintChatHeader = () => chatHeader.paint(hasChatSide() ? note : null, isLlmNote());

  function dropLlmComposer() {
    activeChatComposer?.destroy();
    activeChatComposer?.el.remove();
    activeChatComposer = null;
  }

  function paintLlmComposer() {
    dropLlmComposer();
    const isChat = getMode() === 'view' && !stage.current && isLlmNote();
    viewEl.classList.toggle('llm-chat', isChat);
    prepareModel(isChat);
    if (!isChat) return;
    activeChatComposer = buildChatComposer({
      call,
      onSubmit: (text) => {
        if (llmTurn) {
          setMessage('Another chat is being answered. Stop it, or wait for it, to send this.');
          return false;
        }
        void enqueue(() => sendLlmMessage(text));
        return true;
      },
      onStop: () => controlTurn('stopping', 'llm_stop'),
      onPause: (paused) => controlTurn(paused ? 'paused' : 'running', 'llm_pause', { paused }),
      onRefreshSidebar: () => refreshSidebar(),
      setMessage,
    });
    // in the note's footer, after the last message: part of the page, not laid over it
    footerEl.append(activeChatComposer.el);
    if (turnHere()) activeChatComposer.setTurn(llmTurn.state);
    syncWorking();
  }

  // The answer being written: in which chat, and what it is doing. Not queued: the queue waits for the answer.
  let llmTurn = null; // { noteId, state, boxes, before }
  const turnHere = () => llmTurn?.noteId === note.id;
  function setTurn(turn) {
    llmTurn = turn;
    if (!turn || turnHere()) activeChatComposer?.setTurn(turn?.state);
    syncWorking();
  }
  async function controlTurn(state, command, args = {}) {
    const turn = llmTurn;
    if (!turn || turn.state === 'stopping') return;
    const was = turn.state;
    setTurn({ ...turn, state });
    try {
      await call(command, { noteId: turn.noteId, ...args });
    } catch (e) {
      if (llmTurn?.noteId === turn.noteId) setTurn({ ...turn, state: was });
      setMessage(String(e));
    }
  }

  // A turn the page itself sends streams into the page; one started from a REPL writes what the model has given so far into
  // the chat note, and tells the page (`chat:updated`) to read it again, keeping the box where you are typing.
  let chatRefresh = null; // the refresh in progress, and whether another was asked for meanwhile
  async function refreshChatFromBackend() {
    if (chatRefresh) {
      chatRefresh.again = true;
      return;
    }
    chatRefresh = { again: false };
    try {
      do {
        chatRefresh.again = false;
        if (turnHere() || !isLlmNote() || getMode() !== 'view' || stage.current) return;
        const id = note.id;
        const fresh = await call('get_note', { id });
        if (!fresh || turnHere() || note.id !== id || getMode() !== 'view') return;
        const atEnd = viewEl.scrollHeight - viewEl.scrollTop - viewEl.clientHeight < 120;
        applySaved(fresh);
        const html = await call('render', { content: note.content, contentType: note.content_type, noteId: note.id });
        if (turnHere() || note.id !== id) return;
        bodyEl.innerHTML = html;
        decorate(bodyEl);
        if (atEnd) viewEl.scrollTop = viewEl.scrollHeight;
      } while (chatRefresh.again);
    } catch (e) {
      setMessage(String(e));
    } finally {
      chatRefresh = null;
    }
  }

  /** A tool the model called wants to change a note: ask, and tell the backend the answer (Esc is no). */
  function askToolApproval(payload) {
    // a command to run as you has No chosen: a note is undone easily, your files may not be
    const asYou = payload.toolName === 'run_as_me';
    const dlg = el('dialog', '', { className: 'tool-approval-dialog' });
    const title = el('h3', asYou ? 'Run this command as you?' : `Approve tool write: ${payload.toolName}`);
    const desc = asYou
      ? el('pre', String(payload.summary || '').replace(/^Run as you: /, ''))
      : el('p', payload.summary || 'The tool requested to modify a note.');
    const actions = el('div', '', { className: 'tool-approval-actions' });
    const approveBtn = el('button', asYou ? 'Run' : 'Approve', { type: 'button' });
    const rejectBtn = el('button', asYou ? 'No' : 'Reject', { type: 'button' });
    if (asYou) rejectBtn.autofocus = true;
    const finish = (approved) => {
      dlg.close();
      dlg.remove();
      void call('resolve_tool_approval', { id: payload.id, approved });
    };
    approveBtn.addEventListener('click', () => finish(true));
    rejectBtn.addEventListener('click', () => finish(false));
    dlg.addEventListener('cancel', (e) => {
      e.preventDefault();
      finish(false);
    });
    actions.append(approveBtn, ' ', rejectBtn);
    dlg.append(title, desc, actions);
    document.body.append(dlg);
    dlg.showModal();
  }

  /** Send a post. The queue waits for it to be sent, and not for the answer: the page can be left meanwhile. */
  async function sendLlmMessage(text) {
    syncFromEditor();
    if (!(await save())) return activeChatComposer?.setTurn(null);
    const userPreview = el('div', '', { className: 'llm-user-preview' });
    const streamBox = el('div', '', { className: 'llm-streaming' });
    bodyEl.append(userPreview, streamBox);
    const noteId = note.id;
    // the boxes are drawn again when the page is; the post only until the note's own text has it
    setTurn({ noteId, state: 'running', boxes: [userPreview, streamBox], before: note.content });
    const quoted = text
      .trim()
      .split('\n')
      .map((l) => (l.trim() ? `> ${l}` : '>'))
      .join('\n');
    try {
      userPreview.innerHTML = await call('render', { content: quoted, contentType: 'text/vnd.coqui', noteId });
      decorate(userPreview);
    } catch {
      userPreview.textContent = quoted;
    }
    viewEl.scrollTop = viewEl.scrollHeight;
    void answerTurn(noteId, text, streamBox);
  }

  async function answerTurn(noteId, text, box) {
    const stream = createChatStream({
      box,
      scroller: viewEl,
      render: (content) => call('render_chat_markdown', { content }),
      decorate,
    });
    const offs = []; // the listeners this turn adds, taken away when it ends however it ends
    let updated;
    let failure = '';
    try {
      offs.push(
        await listen('llm:stream', ({ payload }) => {
          if (payload?.noteId === noteId) stream.push(payload.kind, payload.text);
        }),
      );
      offs.push(
        await listen('llm:tool-approval', ({ payload }) => {
          if (payload?.noteId === noteId) askToolApproval(payload);
        }),
      );
      const answer = call('llm_chat', { noteId, prompt: text });
      // pressed before there was a turn to stop or hold: it is told now
      if (llmTurn.state === 'stopping') void call('llm_stop', { noteId });
      else if (llmTurn.state === 'paused') void call('llm_pause', { noteId, paused: true });
      updated = await answer;
    } catch (e) {
      failure = String(e);
    }
    stream.stop();
    for (const off of offs) off();
    await enqueue(async () => {
      setTurn(null);
      setMessage(failure);
      void refreshSidebar();
      if (note.id !== noteId) return; // it was left: the answer is in the note
      updated ??= await call('get_note', { id: noteId }); // a failed turn has kept the post
      if (updated) applySaved(updated);
      await paintView();
      paintModeline();
      if (stage.current || getMode() !== 'view') return;
      viewEl.scrollTop = viewEl.scrollHeight;
      if (!failure) activeChatComposer?.focus();
    });
  }

  /** The page says the model is at work (the aurora around the prompt box shows it) while a chat message or a REPL chat goes on. */
  function syncWorking() {
    chatSide.setSending(turnHere());
    document.documentElement.toggleAttribute('data-working', Boolean(llmTurn && llmTurn.state !== 'paused') || replBusy());
  }

  return {
    isLlmNote,
    hasChatSide,
    paintChatSide,
    paintChatHeader,
    paintLlmComposer,
    dropLlmComposer,
    turnHere,
    /** The boxes of the answer being written here, to put back after the page is drawn again: the post only until the
     *  note's own text has it. */
    turnBoxes: () => (turnHere() ? (note.content === llmTurn.before ? llmTurn.boxes : llmTurn.boxes.slice(1)) : []),
    refreshChatFromBackend,
    syncWorking,
  };
}
