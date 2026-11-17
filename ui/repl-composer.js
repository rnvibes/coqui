// The input of a REPL note: a prompt and a box under the log. Enter runs what is typed, Shift+Enter starts another
// line, and the arrow keys walk back through what was run before (kept by the caller, so a repaint does not lose it).
import { el } from './dom.js';

/** Where the history pointer goes: `pos` is an index into the history, or `length` for the line being typed. */
export function stepHistory(length, pos, dir) {
  return Math.max(0, Math.min(length, pos + dir));
}

/** Whether the caret is on the first line (`dir` -1) or the last (`dir` 1) of `text`, so an arrow key moves through the
 *  history and not the caret. A selection is left to the box. */
export function atEdge(text, start, end, dir) {
  if (start !== end) return false;
  return dir < 0 ? !text.slice(0, start).includes('\n') : !text.slice(end).includes('\n');
}

/**
 * `getPrompt()` gives (a promise of) the prompt to show; `history` is an array of earlier inputs, added to here;
 * `onSubmit(text)` runs an input.
 */
export function buildReplComposer({ getPrompt, history, onSubmit }) {
  const form = el('form', '', { className: 'repl-composer' });
  const prompt = el('span', 'rana> ', { className: 'repl-prompt' });
  const input = el('textarea', '', {
    className: 'repl-input',
    rows: 1,
    spellcheck: false,
    autocomplete: 'off',
    autocapitalize: 'off',
    title: 'Enter runs it; Shift+Enter starts another line; Up and Down go through what you ran',
  });
  form.append(prompt, input);

  let pos = history.length;
  let draft = '';
  let busy = false;

  const fit = () => {
    input.rows = Math.min(10, Math.max(1, input.value.split('\n').length));
  };
  const show = (text) => {
    input.value = text;
    fit();
    input.setSelectionRange(text.length, text.length);
  };

  Promise.resolve(getPrompt?.())
    .then((p) => {
      if (typeof p === 'string') prompt.textContent = p;
    })
    .catch(() => {});

  input.addEventListener('input', fit);
  input.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      form.requestSubmit();
    } else if ((e.key === 'ArrowUp' || e.key === 'ArrowDown') && !e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
      const dir = e.key === 'ArrowUp' ? -1 : 1;
      if (!atEdge(input.value, input.selectionStart, input.selectionEnd, dir)) return;
      const next = stepHistory(history.length, pos, dir);
      if (next === pos) return;
      e.preventDefault();
      if (pos === history.length) draft = input.value;
      pos = next;
      show(pos === history.length ? draft : history[pos]);
    }
  });
  form.addEventListener('submit', (e) => {
    e.preventDefault();
    const text = input.value.replace(/\s+$/, '');
    if (busy || !text.trim()) return;
    busy = true;
    input.disabled = true;
    if (history[history.length - 1] !== text) history.push(text);
    pos = history.length;
    draft = '';
    onSubmit(text);
  });

  return {
    el: form,
    focus: () => input.focus(),
    destroy: () => form.remove(),
  };
}
