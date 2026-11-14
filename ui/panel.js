// The command panel: a band across the bottom of the window, above the modeline, with a
// strip of tabs down its right edge. RANA is the command prompt (the same commands as `:`);
// each other tab is a panel of its own, and one that is not built yet says so in red.

import { invoke } from '@tauri-apps/api/core';
import { EditorView } from 'codemirror';
import { EditorState, Prec } from '@codemirror/state';
import { keymap } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { schemeLanguage } from './lang/language.js';
import { el, icon } from './dom.js';
import { mountSettingsPanel } from './settings.js';

/** The tabs, top to bottom: an id, what the tab says, and its icon. */
export const PANEL_TABS = [
  ['rana', 'RANA', 'terminal'],
  ['settings', 'SETTINGS', 'gear-six'],
  ['note', 'NOTE', 'note'],
  ['query', 'QUERY', 'list-magnifying-glass'],
  ['vault', 'VAULT', 'database'],
  ['about', 'ABOUT', 'info'],
  ['export', 'EXPORT', 'export'],
];

/** The tab ids that have a panel of their own; every other one is "unimplemented". */
const BUILT = new Set(['rana', 'settings']);

/**
 * A folder as the prompt names it: the folder and the one above it, and `~/` for everything before
 * them (a path inside a short enough path is written whole, from the home folder or the root).
 */
export function shortPath(dir) {
  if (!dir) return '';
  const home = dir.match(/^\/(?:Users|home)\/[^/]+(?=\/|$)/);
  const inHome = home !== null;
  const parts = (inHome ? dir.slice(home[0].length) : dir).split('/').filter(Boolean);
  if (inHome && parts.length <= 2) return `~/${parts.join('/')}${parts.length ? '/' : ''}`;
  if (!inHome && parts.length <= 2) return `/${parts.join('/')}${parts.length ? '/' : ''}`;
  return `~/${parts.slice(-2).join('/')}/`;
}

/** What a panel without a body says. */
export function unimplementedText(id) {
  return `UNIMPLEMENTED: the ${id.toUpperCase()} panel is not built yet`;
}

/**
 * Build the panel. `run(text)` evaluates one input of the prompt and returns what to print; `focus()` is the title of the note `*self*` is. Returns the
 * element, `print(text)` to add a line to the RANA log, `toggle()` to show or hide the
 * panel, and `focus()` to open it on RANA with the cursor in the prompt.
 */
export function buildPanel(run, focus = () => '', onToggle = () => {}) {
  const root = el('div', '', { id: 'command-panel', hidden: true });
  const bodies = el('div', '', { className: 'panel-bodies' });
  const strip = el('nav', '', { role: 'tablist', className: 'panel-tabs' });
  const tabs = {};
  const pages = {};

  // RANA: the prompt line, with what the commands said above it
  const log = el('pre', '', { className: 'panel-log' });
  // the prompt is two lines: where you are, and the line you type on
  const form = el('div', '', { className: 'panel-prompt' });
  const label = el('div', '', { className: 'panel-label' });
  const line = el('div', '', { className: 'panel-line' });
  line.append('>');
  form.append(label, line);
  const rana = el('section', '', { role: 'tabpanel' });
  rana.append(log, form);

  // the label names the folder and the note `*self*` is, so a fallback to the scratch note is never a surprise
  let dir = '';
  const refresh = () => {
    // RANA while `*self*` is the scratch note, `@Title` while it is a note
    const title = focus();
    const who = title ? (title.startsWith('@:/') ? title : `@${title}`) : 'RANA';
    label.textContent = `[${[who, dir ? shortPath(dir) : ''].filter(Boolean).join(' ')}]`;
  };
  const setCwd = async () => {
    try {
      dir = (await invoke('list_dir', { path: null })).path;
    } catch {
      // no folder to name: the label is bare
    }
    refresh();
  };
  setCwd();

  const print = (text) => {
    if (!text) return;
    log.append(`${text}\n`);
    log.scrollTop = log.scrollHeight;
  };
  // what the app says about itself, as opposed to what the prompt answers: set apart in the log
  const note = (text) => {
    if (!text) return;
    log.append(el('span', `${text}\n`, { className: 'log-note' }));
    log.scrollTop = log.scrollHeight;
  };
  // The prompt is a one-line editor that reads Scheme: Enter runs what is in it, Esc puts the panel away
  const submit = async () => {
    const text = input.state.doc.toString();
    input.dispatch({ changes: { from: 0, to: input.state.doc.length, insert: '' } });
    if (!text.trim()) return;
    print(`${label.textContent}\n> ${text}`);
    const out = await run(text);
    // an answer, and perhaps notes from the app after it
    if (typeof out === 'string') print(out);
    else {
      print(out.text);
      out.notes.forEach(note);
    }
    refresh();
  };
  const input = new EditorView({
    parent: line,
    state: EditorState.create({
      extensions: [
        Prec.highest(
          keymap.of([
            { key: 'Enter', run: () => (submit(), true) },
            {
              key: 'Escape',
              run: () => {
                root.hidden = true;
                input.contentDOM.blur();
                onToggle();
                return true;
              },
            },
          ]),
        ),
        history(),
        keymap.of([...defaultKeymap, ...historyKeymap]),
        schemeLanguage(),
      ],
    }),
  });

  let refreshSettings = () => {};
  const show = (selected) => {
    for (const [id] of PANEL_TABS) {
      tabs[id].setAttribute('aria-selected', String(id === selected));
      pages[id].hidden = id !== selected;
    }
    if (selected === 'settings') void refreshSettings();
  };
  for (const [id, text, glyph] of PANEL_TABS) {
    tabs[id] = el('button', '', { type: 'button', role: 'tab', title: text });
    tabs[id].append(icon(glyph), ' ', text);
    tabs[id].addEventListener('click', () => show(id));
    pages[id] = id === 'rana' ? rana : el('section', '', { role: 'tabpanel' });
    if (id === 'settings') refreshSettings = mountSettingsPanel(pages[id]);
    else if (!BUILT.has(id)) pages[id].append(el('p', unimplementedText(id), { className: 'not-implemented' }));
    strip.append(tabs[id]);
    bodies.append(pages[id]);
  }
  root.append(bodies, strip);
  show('rana');

  return {
    el: root,
    print,
    note,
    refresh,
    toggle() {
      root.hidden = !root.hidden;
      refresh();
      if (!root.hidden) input.focus();
      onToggle();
      return !root.hidden;
    },
    isOpen: () => !root.hidden,
    focus() {
      root.hidden = false;
      onToggle();
      refresh();
      show('rana');
      input.focus();
    },
  };
}
