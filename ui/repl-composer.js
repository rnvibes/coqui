// The input of a REPL note, as a terminal's (docs/How to use the REPL.rana): a prompt and a box under the log. Enter runs what is typed
// once its parentheses are closed (before that it starts another line, as Shift+Enter always does), Up and Down (or Alt+P
// and Alt+N, from anywhere in the box) walk back through what was run before in any session, Ctrl-R searches it, Tab
// completes a name, Ctrl-C clears the box and Ctrl-L the screen. An input that fails shows why and stays in the box.
import { el } from './dom.js';
import { openParens } from './wysiwyg.js';

/** Names Tab completes in any session, beside the ones it defined: the forms and Coqui's own functions. */
export const BUILTIN_NAMES = [
  'define', 'def', 'def-xml', 'def-css', 'lambda', 'let', 'let*', 'letrec', 'if', 'cond', 'else', 'case', 'when', 'unless',
  'and', 'or', 'begin', 'quote', 'require', 'provide', 'struct', 'map', 'filter', 'apply', 'list', 'length', 'string-append',
  'display', 'displayln', 'newline', 'format', 'time-format', 'modeline-toast', 'note-query', 'note-field', 'note-title',
  'note-tags', 'note-created', 'notes->table', 'note:read', 'note:field-exists?', 'note:links', 'note:backlinks',
  'note:tag-exists?', 'note:exists?', 'note:age', 'param', 'chat', 'get', 'why', 'cancel', 'thinking?', 'responding?',
  'now', '*self*', '*last-note*', '*last-chat*', '*all-notes*', 'reset',
];

/** Whether Enter runs `text`: anything that does not open like code does, and code once every parenthesis is closed. */
export function readyToRun(text) {
  return !/^\s*[([']/.test(text) || openParens(text) <= 0;
}

/** The word before `caret` that Tab completes: what a Scheme name can hold, back to a space, a bracket or a quote. */
export function wordBefore(text, caret) {
  const m = /[^\s()[\]"';`,]*$/.exec(text.slice(0, caret));
  return m ? m[0] : '';
}

/** What Tab does with `word`: the `rest` to add, and the `choices` when there is more than one. */
export function complete(word, names) {
  if (!word) return { rest: '', choices: [] };
  const choices = [...new Set(names)].filter((n) => n.startsWith(word) && n !== word).sort();
  if (!choices.length) return { rest: '', choices };
  let common = choices[0];
  for (const c of choices) while (!c.startsWith(common)) common = common.slice(0, -1);
  return { rest: common.slice(word.length) + (choices.length === 1 ? ' ' : ''), choices: choices.length === 1 ? [] : choices };
}

/** The index of the latest input before `from` that holds `term`, or -1. */
export function searchBack(history, term, from) {
  for (let i = Math.min(from, history.length) - 1; i >= 0; i--) if (history[i].includes(term)) return i;
  return -1;
}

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
 * `getPrompt()` gives (a promise of) the prompt to show; `history` is an array of earlier inputs, added to here; `names`
 * the names this session defined, for Tab; `onSubmit(text)` runs an input and gives (a promise of) nothing when it worked,
 * or the reason it did not; `onClear()` clears the screen (Ctrl-L).
 */
export function buildReplComposer({ getPrompt, history, names = [], onSubmit, onClear = () => {} }) {
  const form = el('form', '', { className: 'repl-composer' });
  const prompt = el('span', 'rana> ', { className: 'repl-prompt' });
  const input = el('textarea', '', {
    className: 'repl-input',
    rows: 1,
    spellcheck: false,
    autocomplete: 'off',
    autocapitalize: 'off',
    title: 'Enter runs it once its parentheses are closed; Shift+Enter starts another line; Up and Down go through what you ran, Ctrl-R searches it; Tab completes a name; Ctrl-C clears the box, Ctrl-L the screen',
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
  let search = null; // Ctrl-R: { term, at } while searching back through the history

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
    search = null;
    if (!sticky) hideToast();
  });
  /** Put `text` in at the caret, in place of any selection. */
  const insert = (text) => {
    input.setRangeText(text, input.selectionStart, input.selectionEnd, 'end');
    fit();
  };
  /** Ctrl-R: the latest input before the one shown that holds what was typed when the search began, and again further back. */
  const searchHistory = () => {
    if (!search) search = { term: input.value, at: pos };
    const found = searchBack(history, search.term, search.at);
    if (found < 0) return showToast(`(reverse-i-search) nothing earlier holds “${search.term}”`, 'notice');
    if (pos === history.length) draft = input.value;
    search.at = pos = found;
    show(history[found]);
    showToast(`(reverse-i-search) “${search.term}”: Ctrl-R again for an earlier one`, 'notice');
  };
  const ctrl = (e, key) => e.ctrlKey && !e.metaKey && !e.altKey && e.key.toLowerCase() === key;
  input.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    if (e.key !== 'r' || !e.ctrlKey) search = search && e.key === 'Control' ? search : null;
    // Alt+P and Alt+N by the physical key: on a Mac, Option+P types a different letter
    if (e.altKey && !e.ctrlKey && !e.metaKey && (e.code === 'KeyP' || e.code === 'KeyN')) {
      e.preventDefault();
      walk(e.code === 'KeyP' ? -1 : 1);
    } else if (ctrl(e, 'r')) {
      e.preventDefault();
      searchHistory();
    } else if (ctrl(e, 'c') && input.selectionStart === input.selectionEnd) {
      // with text selected it is left to copy; with none, as in a terminal, what is typed goes
      e.preventDefault();
      show('');
      pos = history.length;
      draft = '';
      hideToast();
    } else if (ctrl(e, 'l')) {
      e.preventDefault();
      onClear();
    } else if (e.key === 'Tab' && !e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      const word = wordBefore(input.value, input.selectionStart);
      if (!word) return insert('  ');
      const { rest, choices } = complete(word, [...names, ...BUILTIN_NAMES]);
      if (rest) insert(rest);
      if (choices.length && !rest.trim()) showToast(choices.slice(0, 24).join('  ') + (choices.length > 24 ? '  …' : ''), 'notice');
    } else if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      // code runs once its parentheses are closed; until then Enter starts another line, as at a Scheme prompt
      if (readyToRun(input.value)) form.requestSubmit();
      else insert('\n');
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
    /** The inputs of every session, oldest first, as the backend read them from the logs: Up starts from the newest. */
    setHistory: (list) => {
      history.splice(0, history.length, ...list);
      pos = history.length;
    },
    /** The names this session has defined, for Tab. */
    setNames: (list) => {
      names.splice(0, names.length, ...list);
    },
    /** What is typed in the box, and put something there: the page is drawn again around the box when a chat answers. */
    value: () => input.value,
    setValue: (text) => {
      if (text) show(text);
    },
    destroy: () => form.remove(),
  };
}
