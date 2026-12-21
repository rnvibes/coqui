// The compact note editor at the top of an `<interstitial-log/>`. The backend supplies its note id and timestamps entries.
import { Compartment, EditorState, Prec } from '@codemirror/state';
import { EditorView, keymap } from '@codemirror/view';
import { insertNewlineAndIndent } from '@codemirror/commands';
import { noteEditorExtensions } from './note-editor.js';

const editors = new WeakMap();

/** Focus the journal's editor when the rendered log requests it. */
export function focusLogInput(target) {
  const host = target.querySelector('[data-log-note][data-log-focus]');
  if (host) editors.get(host)?.focus();
}

/** An unfinished entry keeps the landing on its day when midnight passes. */
export function logInputText(target) {
  return [...target.querySelectorAll('[data-log-note]')].map((host) => editors.get(host)?.state.doc.toString() || '').join('\n');
}

/** Enter submits; Shift+Enter inserts a newline. The note's core supplies all other editing behavior. */
export function addLogInputs(target, onEntry, call) {
  for (const cell of target.querySelectorAll('td.interstitial-now')) startClock(cell);
  const mounted = [];
  for (const box of target.querySelectorAll('input[data-log-note]')) {
    const host = document.createElement('div');
    host.className = 'interstitial-log-input';
    host.dataset.logNote = box.dataset.logNote;
    if (box.hasAttribute('data-log-focus')) host.dataset.logFocus = '';
    box.replaceWith(host);
    let submitting = false;
    const editable = new Compartment();
    const view = new EditorView({
      parent: host,
      doc: box.value,
      extensions: [
        Prec.highest(keymap.of([
          { key: 'Enter', run: (view) => {
            if (view.composing || submitting) return true;
            const text = view.state.doc.toString().trim();
            if (!text) return true;
            submitting = true;
            view.dispatch({ effects: editable.reconfigure(EditorView.editable.of(false)) });
            Promise.resolve(onEntry(host.dataset.logNote, text)).finally(() => {
              submitting = false;
              if (host.isConnected) view.dispatch({ effects: editable.reconfigure(EditorView.editable.of(true)) });
            });
            return true;
          } },
          { key: 'Shift-Enter', run: insertNewlineAndIndent },
          { key: 'Escape', run: (view) => { view.contentDOM.blur(); return true; } },
        ])),
        editable.of(EditorView.editable.of(true)),
        EditorState.transactionFilter.of((tr) => submitting && tr.docChanged ? [] : tr),
        noteEditorExtensions({ contentType: 'text/vnd.coqui', call }),
        EditorView.contentAttributes.of({ 'aria-label': 'Journal entry', 'aria-multiline': 'true' }),
        EditorView.theme({
          '&': { height: 'calc(3lh + 8px)' },
          '.cm-scroller': { overflow: 'auto' },
          '.cm-content': { minHeight: '100%' },
        }),
      ],
    });
    editors.set(host, view);
    mounted.push([host, view]);
  }
  if (!mounted.length) return;
  // Rendered logs can also live in stages and extracted views. Retire each editor when its host leaves the document.
  const observer = new MutationObserver(() => {
    for (let i = mounted.length - 1; i >= 0; i--) {
      const [host, view] = mounted[i];
      if (host.isConnected) continue;
      view.destroy();
      editors.delete(host);
      mounted.splice(i, 1);
    }
    if (!mounted.length) observer.disconnect();
  });
  observer.observe(target.ownerDocument.body, { childList: true, subtree: true });
}

/**
 * The clock in the entry row: the time an entry made now will have (the hour without a zero, the minutes with one, as
 * the log shows the others), kept up to date while the page is there. Its colon blinks, so it is the one that is live.
 */
export function startClock(cell) {
  const part = (className, text) => {
    const span = document.createElement('span');
    span.className = className;
    span.textContent = text;
    return span;
  };
  const [hours, colon, minutes] = [part('clock-h', ''), part('clock-colon', ':'), part('clock-m', '')];
  cell.replaceChildren(hours, colon, minutes);
  let shown = '';
  const tick = () => {
    if (!cell.isConnected) return clearInterval(timer); // the page was drawn again
    const now = new Date();
    const text = `${now.getHours()}:${String(now.getMinutes()).padStart(2, '0')}`;
    if (text === shown) return;
    shown = text;
    hours.textContent = String(now.getHours());
    minutes.textContent = String(now.getMinutes()).padStart(2, '0');
  };
  const timer = setInterval(tick, 1000);
  tick();
}
