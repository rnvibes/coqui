// What is around a chat being read: the bar on its right, which is drawn by the backend and folds away, and the header
// of its note, with its tokens and the buttons of its model.
import { el, icon } from './dom.js';
import { straightQuotes } from './quotes.js';
import { chatTokenStats, tokensText } from './modeline.js';

const STATE_KEY = 'coqui-chat-side-folded';
const HOVER_MS = 3000;

const kept = () => {
  try {
    return localStorage.getItem(STATE_KEY) === 'true';
  } catch {
    return false;
  }
};

/** The bar. `draw(noteId)` gives its page, `onChange` is told of its controls, and `onTitle(noteId)` has the model title it. */
export function createChatSide({ draw, onChange, onTitle }) {
  const side = el('section', '', { id: 'chat-side', hidden: true });
  side.setAttribute('aria-label', 'Chat settings');
  const body = el('div', '', { className: 'chat-side-body' });
  side.append(body, el('div', '', { className: 'chat-side-edge' }));
  side.classList.toggle('folded', kept());
  function toggle() {
    const folded = side.classList.toggle('folded');
    try {
      localStorage.setItem(STATE_KEY, String(folded));
    } catch {
      // it only starts as it first was
    }
  }

  let shown = null; // the note it is of
  let titling = null; // the chat the model is titling
  let sending = false;
  let ticket = 0;
  const sparkle = () => body.querySelector('[data-chat-action="title"]');
  const sync = () => {
    const b = sparkle();
    if (!b) return;
    b.setAttribute('aria-disabled', String(sending || titling !== null));
    b.classList.toggle('working', titling === shown);
  };

  body.addEventListener('change', onChange);
  // an expression's quotes are straight, whatever macOS made of them
  body.addEventListener('input', (e) => {
    const at = e.target;
    if (at.tagName !== 'TEXTAREA') return;
    const plain = straightQuotes(at.value);
    if (plain === at.value) return;
    const { selectionStart, selectionEnd } = at;
    at.value = plain;
    at.setSelectionRange(selectionStart, selectionEnd);
  });
  body.addEventListener('click', async (e) => {
    const b = e.target.closest?.('a');
    if (!b) return;
    e.preventDefault();
    if (b !== sparkle() || b.getAttribute('aria-disabled') === 'true') return;
    titling = b.dataset.note;
    sync();
    try {
      await onTitle(titling);
    } finally {
      titling = null;
      sync();
    }
  });

  const half = () => {
    const at = document.activeElement;
    return at?.dataset?.bind && body.contains(at) ? at : null;
  };
  /** The bar of `noteId`, or no bar. What is being typed in it stays. */
  async function paint(noteId) {
    const mine = ++ticket;
    side.hidden = !noteId;
    if (noteId !== shown) body.replaceChildren();
    shown = noteId;
    if (!noteId) return;
    let html;
    try {
      html = await draw(noteId);
    } catch (e) {
      html = '';
      if (mine === ticket) body.replaceChildren(el('p', String(e), { className: 'component-error' }));
    }
    if (mine !== ticket || !html) return;
    const at = half();
    const typed = at && at.matches('textarea, input:not([type=checkbox])') && at.value !== at.defaultValue;
    if (typed) {
      // drawn when it is left, so a value being typed is neither lost nor kept from being saved
      at.addEventListener('blur', () => setTimeout(() => shown === noteId && void paint(noteId)), { once: true });
      return;
    }
    const bind = at?.dataset.bind;
    body.innerHTML = html;
    sync();
    if (bind) body.querySelector(`[data-bind="${CSS.escape(bind)}"]`)?.focus();
  }

  return {
    el: side,
    paint,
    toggle,
    folded: () => side.classList.contains('folded'),
    setSending: (on) => {
      sending = on;
      sync();
    },
  };
}

/** The header: shown when the pointer has been on the text for a while, until it leaves the note. */
export function createChatHeader({ host, viewEl, textEl, onSetup, onModel }) {
  const tokens = el('span', '', { className: 'chat-tokens' });
  const setup = el('button', '', { type: 'button', className: 'side-btn' });
  setup.append(icon('download-simple'), ' Set Up…');
  setup.title = 'Download a model, or set one up step by step';
  setup.addEventListener('click', () => onSetup());
  const model = el('button', '', { type: 'button', className: 'side-btn' });
  model.addEventListener('click', () => onModel());
  const buttons = el('span', '', { className: 'chat-head-buttons' });
  buttons.append(setup, model);
  const head = el('div', '', { className: 'chat-head' });
  head.append(tokens, buttons);

  let timer = 0;
  const stop = () => {
    clearTimeout(timer);
    timer = 0;
  };
  const hide = () => {
    stop();
    head.classList.remove('shown');
  };
  textEl.addEventListener('pointerenter', () => {
    if (!head.isConnected || timer) return;
    timer = setTimeout(() => head.classList.add('shown'), HOVER_MS);
  });
  textEl.addEventListener('pointerleave', () => {
    // once it is shown, only leaving the note puts it away
    if (!head.classList.contains('shown')) stop();
  });
  viewEl.addEventListener('pointerleave', hide);

  let of = null;
  let text = null;
  return {
    /** For `note`, or for none; `counted` is whether it has tokens to say. */
    paint(note, counted) {
      if (!note) {
        hide();
        of = null;
        return head.remove();
      }
      if (of !== note.id) {
        hide();
        of = note.id;
      }
      if (!head.isConnected) host.append(head);
      const spec = note.fields.find((f) => f.name === 'model')?.text.trim() ?? '';
      const label = `${spec ? 'Change' : 'Set'} Model`;
      if (model.dataset.label !== label) {
        model.dataset.label = label;
        model.replaceChildren(icon('cube'), ` ${label}`);
      }
      model.title = spec || 'Choose a model’s .gguf file';
      tokens.hidden = !counted;
      if (counted && text !== note.content) {
        text = note.content;
        tokens.textContent = tokensText(chatTokenStats(text));
      }
    },
  };
}
