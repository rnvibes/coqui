// Writing a Rana note: lists that go on by themselves, Scheme mode inside an `@(...)` (a `)` for a cursor and its
// parentheses in colours by depth), and WYSIWYG mode, where the blocks that are done are drawn as the page and only the
// block being written is text. See docs/How WYSIWYG mode works.rana.

import { EditorView, Decoration, ViewPlugin, WidgetType, keymap } from '@codemirror/view';
import { StateField, StateEffect, Prec, RangeSetBuilder } from '@codemirror/state';
import { syntaxTree } from '@codemirror/language';
import { sexprLength } from './lang/sexpr.js';

// ---- lists ----------------------------------------------------------------------------------------------------------

/**
 * The marks a list line starts with: its indentation, its chain of `*` (bullet) and `+` (numbered), and its task box if
 * it has one. `length` is how much of the line that is, with the spaces after. Null for a line that is not an item.
 */
export function listPrefix(line) {
  const m = /^([ \t]*)([*+]+)[ \t](\[[ xX]\](?:[ \t]|$))?/.exec(line);
  if (!m) return null;
  return { indent: m[1], chain: m[2], box: m[3] ? m[3].slice(0, 3) : null, length: m[0].length };
}

/** The marks the next item starts with: the same chain, and an empty box if this one had a box, ticked or not. */
export const nextPrefix = (p) => `${p.indent}${p.chain} ${p.box ? '[ ] ' : ''}`;

/** Whether the marks at the start of the line at `from` are a list's to the grammar (not a fence's or a raw body's). */
function isListLine(state, from, p) {
  const at = from + p.indent.length;
  for (let n = syntaxTree(state).resolveInner(at + 1, -1); n; n = n.parent) if (n.name === 'ListMark') return n.from === at;
  return false;
}

/** The list item the cursor is in, when there is one cursor and its line is an item. */
function itemAtCursor(state) {
  const sel = state.selection.main;
  if (!sel.empty || state.selection.ranges.length > 1) return null;
  const line = state.doc.lineAt(sel.head);
  const p = listPrefix(line.text);
  if (!p || !isListLine(state, line.from, p)) return null;
  return { line, p, head: sel.head };
}

/** The line start of the item whose marks were just filled in by Enter, until anything else is done to it. */
const setFilled = StateEffect.define();
const filled = StateField.define({
  create: () => -1,
  update(at, tr) {
    for (const e of tr.effects) if (e.is(setFilled)) return e.value;
    if (at < 0) return at;
    if (tr.docChanged) return -1;
    return tr.selection && tr.state.doc.lineAt(tr.state.selection.main.head).from !== at ? -1 : at;
  },
});

/** Enter in an item: the next item, with the same marks. In an empty item: one level out, or out of the list. */
function continueList(view) {
  const { state } = view;
  if (schemeOpenAt(state, state.selection.main.head) !== null) return false; // Enter in an expression is a newline
  const item = itemAtCursor(state);
  if (!item || item.head < item.line.from + item.p.length) return false;
  const { line, p, head } = item;
  if (line.text.slice(p.length).trim() === '' && head === line.to) {
    if (p.chain.length > 1) {
      // one level out: the last mark goes, and a box stays a box
      const insert = nextPrefix({ ...p, chain: p.chain.slice(0, -1) });
      view.dispatch({ changes: { from: line.from, to: line.to, insert }, selection: { anchor: line.from + insert.length }, userEvent: 'input' });
    } else {
      // out of the list: the marks go, and the blank line left ends it
      view.dispatch({ changes: { from: line.from, to: line.to, insert: '\n' }, selection: { anchor: line.from + 1 }, userEvent: 'input', scrollIntoView: true });
    }
    return true;
  }
  const insert = `\n${nextPrefix(p)}`;
  view.dispatch({
    changes: { from: head, insert },
    selection: { anchor: head + insert.length },
    effects: setFilled.of(head + 1),
    userEvent: 'input',
    scrollIntoView: true,
  });
  return true;
}

/** The nearest item above the line at `from` in the same list (no blank line between), or null. */
function itemAbove(state, from) {
  for (let n = state.doc.lineAt(from).number - 1; n >= 1; n--) {
    const line = state.doc.line(n);
    if (line.text.trim() === '') return null;
    const p = listPrefix(line.text);
    if (p && isListLine(state, line.from, p)) return p;
  }
  return null;
}

/** Tab: one level in, by one more of the item's last mark. An item goes one level deeper than the one above it at most. */
function nestItem(view) {
  const item = itemAtCursor(view.state);
  if (!item) return false;
  const { line, p } = item;
  const above = itemAbove(view.state, line.from);
  if (!above || above.chain.length < p.chain.length) return true; // nothing to go in under: Tab does nothing here
  const at = line.from + p.indent.length + p.chain.length;
  view.dispatch({ changes: { from: at, insert: p.chain.at(-1) }, userEvent: 'input' });
  return true;
}

/** Shift-Tab: one level out, by the item's last mark. */
function unnestItem(view) {
  const item = itemAtCursor(view.state);
  if (!item) return false;
  const { line, p } = item;
  if (p.chain.length < 2) return true;
  const at = line.from + p.indent.length + p.chain.length - 1;
  view.dispatch({ changes: { from: at, to: at + 1 }, userEvent: 'delete' });
  return true;
}

/** Backspace on marks Enter has just filled in: they go in one stroke, and the cursor is back at the end of the item above. */
function unfillItem(view) {
  const { state } = view;
  const at = state.field(filled, false);
  if (at === undefined || at < 1) return false;
  const item = itemAtCursor(state);
  if (!item || item.line.from !== at || item.head !== item.line.to || item.line.text.length !== item.p.length) return false;
  view.dispatch({ changes: { from: at - 1, to: item.line.to }, selection: { anchor: at - 1 }, userEvent: 'delete' });
  return true;
}

/** Lists that go on by themselves: Enter, Tab, Shift-Tab and Backspace in a list item. */
export function listKeys() {
  return [
    filled,
    Prec.high(
      keymap.of([
        { key: 'Enter', run: continueList },
        { key: 'Tab', run: nestItem },
        { key: 'Shift-Tab', run: unnestItem },
        { key: 'Backspace', run: unfillItem },
      ]),
    ),
  ];
}

// ---- Scheme -----------------------------------------------------------------------------------------------------------

/** The text as the input of the shared scanner (`sexpr.js`), from `base`. */
const inputOf = (text, base) => ({ peek: (n) => (base + n < text.length ? text.charCodeAt(base + n) : -1) });

/** Where the paragraph around `pos` begins and ends: an expression cannot run past a blank line, as the parser reads it. */
function paragraphAround(doc, pos) {
  let first = doc.lineAt(pos);
  while (first.number > 1) {
    const prev = doc.line(first.number - 1);
    if (prev.text.trim() === '') break;
    first = prev;
  }
  let last = doc.lineAt(pos);
  while (last.number < doc.lines) {
    const next = doc.line(last.number + 1);
    if (next.text.trim() === '') break;
    last = next;
  }
  return { from: first.from, to: last.to };
}

/** Nodes in which an `@(` is not an expression: code, comments, and a script's body (Scheme already). */
const NOT_PROSE = new Set(['InlineCode', 'CodeBody', 'Comment', 'ScriptBody', 'MathBody', 'Escape']);

function inProse(state, at) {
  for (let n = syntaxTree(state).resolveInner(at, 1); n; n = n.parent) if (NOT_PROSE.has(n.name)) return false;
  return true;
}

/**
 * Where the `(` is of the `@(...)` that `pos` is inside and that is still open there (not closed before `pos`), or
 * null. This is Scheme mode: the cursor is a `)`, and Enter is a newline.
 */
export function schemeOpenAt(state, pos) {
  const { from, to } = paragraphAround(state.doc, pos);
  const text = state.doc.sliceString(from, to);
  let found = null;
  for (let i = text.indexOf('@('); i >= 0 && from + i < pos; i = text.indexOf('@(', i + 1)) {
    if (i > 0 && text[i - 1] === '\\') continue;
    const len = sexprLength(inputOf(text, i + 1), 0);
    const end = len ? from + i + 1 + len : Infinity; // never closed: open to the end
    if (end > pos && pos > from + i + 1 && inProse(state, from + i + 1)) {
      found = from + i + 1;
      break; // the first one still open holds any after it
    }
  }
  return found;
}

/** How many colours the parentheses cycle through. */
export const RAINBOW = 5;

/**
 * The parentheses and brackets in Scheme source `text`, each with its depth (0 for the outermost): strings, comments,
 * characters and templates are stepped over. A closer with nothing open has depth -1.
 */
export function parenDepths(text) {
  return scanParens(text).marks;
}

/** How many parentheses and brackets are still open at the end of Scheme source `text`: 0 when it is whole. */
export const openParens = (text) => scanParens(text).depth;

function scanParens(text) {
  const out = [];
  let depth = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === '"') {
      for (i++; i < text.length && text[i] !== '"'; i++) if (text[i] === '\\') i++;
    } else if (c === ';') {
      while (i + 1 < text.length && text[i + 1] !== '\n') i++;
    } else if (c === '#' && text[i + 1] === '\\') i += 2;
    else if (c === '#' && text[i + 1] === '|') {
      let open = 1;
      for (i += 2; i < text.length && open > 0; i++) {
        if (text[i] === '#' && text[i + 1] === '|') open++, i++;
        else if (text[i] === '|' && text[i + 1] === '#') open--, i++;
      }
      i--;
    } else if (c === '(' || c === '[') out.push([i, depth++]);
    else if (c === ')' || c === ']') out.push([i, depth > 0 ? --depth : -1]);
  }
  return { marks: out, depth };
}

/** The stretches of the document that are Scheme: script bodies, closed `@(...)`s, the open one, or all of a Scheme note. */
function schemeRegions(view) {
  const { state } = view;
  const tree = syntaxTree(state);
  if (tree.type.name === 'Program') return [{ from: 0, to: state.doc.length }];
  const out = [];
  for (const { from, to } of view.visibleRanges) {
    tree.iterate({
      from,
      to,
      enter(n) {
        if (n.name === 'ScriptBody') out.push({ from: n.from, to: n.to });
        else if (n.name === 'InlineScript') out.push({ from: n.from + 1, to: n.to });
        else return;
        return false;
      },
    });
  }
  const open = schemeOpenAt(state, state.selection.main.head);
  if (open !== null) out.push({ from: open, to: paragraphAround(state.doc, open).to });
  return out;
}

const rainbowMarks = Array.from({ length: RAINBOW }, (_, k) => Decoration.mark({ class: `cm-rainbow cm-rainbow-${k}` }));
const strayMark = Decoration.mark({ class: 'cm-rainbow-stray' });

/** Scheme mode: parentheses coloured by depth, and the editor marked while the cursor is inside an open `@(`. */
export function schemeInput() {
  const plugin = ViewPlugin.fromClass(
    class {
      constructor(view) {
        this.decorations = this.paint(view);
      }
      update(u) {
        if (u.docChanged || u.viewportChanged || u.selectionSet || syntaxTree(u.startState) !== syntaxTree(u.state)) {
          this.decorations = this.paint(u.view);
        }
      }
      paint(view) {
        const { state } = view;
        const inScheme = schemeOpenAt(state, state.selection.main.head) !== null;
        // a class on the editor is a DOM write, done after the update
        queueMicrotask(() => view.dom.classList.toggle('cm-scheme-mode', inScheme));
        const marks = [];
        for (const r of schemeRegions(view)) {
          for (const [i, d] of parenDepths(state.doc.sliceString(r.from, r.to))) {
            marks.push([r.from + i, d < 0 ? strayMark : rainbowMarks[d % RAINBOW]]);
          }
        }
        marks.sort((a, b) => a[0] - b[0]);
        const b = new RangeSetBuilder();
        let last = -1;
        for (const [at, mark] of marks) if (at > last) b.add(at, at + 1, mark), (last = at);
        return b.finish();
      }
    },
    { decorations: (v) => v.decorations },
  );
  return plugin;
}

// ---- WYSIWYG ----------------------------------------------------------------------------------------------------------

/** Where the open block starts, and the page of everything before it. */
const setSplit = StateEffect.define();

class PageWidget extends WidgetType {
  constructor(html, decorate) {
    super();
    this.html = html;
    this.decorate = decorate;
  }
  eq(other) {
    return other.html === this.html;
  }
  toDOM(view) {
    const page = document.createElement('div');
    page.className = 'wysiwyg-page note-body';
    page.innerHTML = this.html;
    this.decorate?.(page);
    // the page is read here, not used: a click on it is a click at the end, where the writing is
    page.addEventListener('mousedown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      view.dispatch({ selection: { anchor: view.state.doc.length }, scrollIntoView: true });
      view.focus();
    });
    return page;
  }
  ignoreEvent() {
    return true;
  }
}

/**
 * WYSIWYG mode. `openBlock(text)` is where the block still being written begins (the backend's `open_block`), and
 * `render(text)` the page of the text before it. `decorate(el)` finishes a drawn page, as the view does.
 */
export function wysiwyg({ openBlock, render, decorate }) {
  const cache = new Map(); // the pages last drawn, by their text: Backspace into a block and out again draws nothing
  const remember = (text, html) => {
    cache.delete(text);
    cache.set(text, html);
    if (cache.size > 8) cache.delete(cache.keys().next().value);
  };

  const split = StateField.define({
    create: () => ({ open: 0, html: null }),
    update(value, tr) {
      for (const e of tr.effects) if (e.is(setSplit)) return e.value;
      if (!tr.docChanged || value.html === null) return value;
      // a change before the open block reopens what it touched, until the backend says where the block starts now
      let open = tr.changes.mapPos(value.open, -1);
      const doc = tr.state.doc;
      if (open > 0 && open <= doc.length && doc.lineAt(open).from !== open) open = doc.lineAt(open).from;
      if (open === value.open && !tr.changes.touchesRange(0, value.open)) return value;
      const html = cache.get(doc.sliceString(0, open)) ?? value.html;
      return { open, html };
    },
    provide: (f) => [
      EditorView.decorations.from(f, ({ open, html }) =>
        html === null || open < 1 ? Decoration.none : Decoration.set([Decoration.replace({ widget: new PageWidget(html, decorate), block: true }).range(0, open - 1)]),
      ),
      EditorView.atomicRanges.of((view) => {
        const { open, html } = view.state.field(f);
        return html === null || open < 1 ? Decoration.none : Decoration.set([Decoration.mark({}).range(0, open)]);
      }),
    ],
  });

  /** Backspace at the start of the open block takes the newline before it, and the block above opens again. */
  function reopen(view) {
    const { open, html } = view.state.field(split);
    const sel = view.state.selection.main;
    if (html === null || !sel.empty || sel.head !== open || open < 1) return false;
    view.dispatch({ changes: { from: open - 1, to: open }, userEvent: 'delete', scrollIntoView: true });
    return true;
  }

  const sync = ViewPlugin.fromClass(
    class {
      constructor(view) {
        this.view = view;
        this.ticket = 0;
        this.timer = null;
        this.schedule(0);
      }
      update(u) {
        if (u.docChanged) this.schedule(40);
      }
      schedule(ms) {
        clearTimeout(this.timer);
        this.timer = setTimeout(() => void this.run(), ms);
      }
      async run() {
        const ticket = ++this.ticket;
        const view = this.view;
        const text = view.state.doc.toString();
        let open;
        try {
          open = await openBlock(text);
        } catch {
          return;
        }
        if (ticket !== this.ticket) return;
        const prefix = text.slice(0, open);
        let html = cache.get(prefix);
        if (html === undefined) {
          try {
            html = open > 0 ? await render(prefix) : '';
          } catch (e) {
            html = `<div class="error">${String(e).replace(/[&<>]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;' })[c])}</div>`;
          }
          remember(prefix, html);
        }
        if (ticket !== this.ticket) return;
        const doc = view.state.doc;
        // what was drawn must still be what is there, up to a line start
        if (doc.sliceString(0, open) !== prefix || (open < doc.length && doc.lineAt(open).from !== open)) return;
        const now = view.state.field(split);
        if (now.open === open && now.html === html) return;
        view.dispatch({ effects: [setSplit.of({ open, html }), ...(view.hasFocus ? [EditorView.scrollIntoView(view.state.selection.main.head)] : [])] });
      }
      destroy() {
        clearTimeout(this.timer);
        this.ticket++;
      }
    },
  );

  return [split, sync, Prec.highest(keymap.of([{ key: 'Backspace', run: reopen }])), EditorView.editorAttributes.of({ class: 'cm-wysiwyg' })];
}
