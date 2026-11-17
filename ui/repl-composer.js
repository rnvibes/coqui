// The input of a REPL note: a prompt and a box under the log. Enter runs what is typed, Shift+Enter starts another
// line, and Up and Down (or Alt+P and Alt+N, from anywhere in the box) walk back through what was run before (kept by the
// caller, so a repaint does not lose it). An input that fails shows why in a toast and stays in the box to be edited.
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
 * `onSubmit(text)` runs an input and gives (a promise of) nothing when it worked, or the reason it did not.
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
  const toast = el('div', '', { className: 'repl-toast', role: 'alert', hidden: true });
  // the toast is a line of the page, between what was asked and the prompt (not over the log), so what is said about a
  // chat reads as part of it: the question, how it is going, then the answer, then the prompt again
  const row = el('div', '', { className: 'repl-row' });
  row.append(prompt, input);
  form.append(toast, row);

  let pos = history.length;
  let draft = '';
  let busy = false;

  // as tall as what is typed is once it wraps to the box (a long line is several lines, not one); the css caps it
  const fit = () => {
    input.style.height = 'auto';
    if (input.scrollHeight > 0) input.style.height = `${input.scrollHeight}px`;
  };
  // and again when the box changes width (the window, the sidebar, a prompt that is longer than it was)
  if (typeof ResizeObserver !== 'undefined') {
    let width = 0;
    new ResizeObserver(() => {
      if (input.clientWidth === width) return;
      width = input.clientWidth;
      fit();
    }).observe(input);
  }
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

  let toastTimer = null;
  let sticky = false;
  const hideToast = () => {
    clearTimeout(toastTimer);
    sticky = false;
    toast.hidden = true;
  };
  /**
   * `kind` is 'error' (an input that did not run) or 'notice' (something the REPL says that is not part of the log). A
   * toast stays for ten seconds and goes when you type; a `stay` one is about something still going on (a chat), so it
   * stays until the page takes it away.
   */
  const showToast = (text, kind = 'error', stay = false) => {
    const appears = toast.hidden;
    toast.textContent = text;
    toast.className = kind === 'notice' ? 'repl-toast notice' : 'repl-toast';
    toast.setAttribute('role', kind === 'notice' ? 'status' : 'alert');
    toast.hidden = false;
    // the line makes the page one line longer: stay at the end of it, so it is not under the prompt, which is held to the
    // bottom of the window while there is more page than window
    if (appears && form.parentElement) form.parentElement.scrollTop = form.parentElement.scrollHeight;
    sticky = stay;
    clearTimeout(toastTimer);
    if (!stay) toastTimer = setTimeout(hideToast, 10000);
  };
  /** Go to the previous (-1) or next (1) input. */
  const walk = (dir) => {
    const next = stepHistory(history.length, pos, dir);
    if (next === pos) return false;
    if (pos === history.length) draft = input.value;
    pos = next;
    show(pos === history.length ? draft : history[pos]);
    return true;
  };

  input.addEventListener('input', () => {
    fit();
    if (!sticky) hideToast();
  });
  input.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    // Alt+P and Alt+N by the physical key: on a Mac, Option+P types a different letter
    if (e.altKey && !e.ctrlKey && !e.metaKey && (e.code === 'KeyP' || e.code === 'KeyN')) {
      e.preventDefault();
      walk(e.code === 'KeyP' ? -1 : 1);
    } else if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      form.requestSubmit();
    } else if ((e.key === 'ArrowUp' || e.key === 'ArrowDown') && !e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey) {
      const dir = e.key === 'ArrowUp' ? -1 : 1;
      if (!atEdge(input.value, input.selectionStart, input.selectionEnd, dir)) return;
      if (walk(dir)) e.preventDefault();
    }
  });
  form.addEventListener('submit', (e) => {
    e.preventDefault();
    const text = input.value.replace(/\s+$/, '');
    if (busy || !text.trim()) return;
    busy = true;
    input.disabled = true;
    hideToast();
    const added = history[history.length - 1] !== text;
    if (added) history.push(text);
    pos = history.length;
    draft = '';
    Promise.resolve(onSubmit(text))
      .then((reason) => {
        if (!reason) return; // it worked: the page is drawn again, with a new box
        // it did not: say why, and leave the input to be edited (it is not a command to remember)
        if (added && history[history.length - 1] === text) history.pop();
        pos = history.length;
        busy = false;
        input.disabled = false;
        showToast(String(reason));
        input.focus();
      })
      .catch(() => {});
  });

  return {
    el: form,
    focus: () => input.focus(),
    /** Say something above the prompt that is not an error and not part of the log (a chat started, what the model is doing). */
    notice: (text, { stay = false } = {}) => showToast(text, 'notice', stay),
    /** An error that is not about the input in the box (a chat that failed), kept until you type or it is cleared. */
    error: (text) => showToast(text, 'error', false),
    /** Take away what is being said (a chat that is done). */
    clearNotice: hideToast,
    /** What is typed in the box, and put something there: the page is drawn again around the box when a chat answers. */
    value: () => input.value,
    setValue: (text) => {
      if (text) show(text);
    },
    destroy: () => form.remove(),
  };
}
