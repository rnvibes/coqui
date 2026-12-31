// Live mode: a Rana note edited in place and read as its page. The marks of a heading, a format, a link, a quote or a
// list item are hidden, and are text again where the cursor is; a task's box can be ticked. Only what is drawn changes:
// the text is the note's own, mark for mark. An `@(...)`, a `{{...}}`, a table, maths, code and a tag are drawn as what they
// show, which the backend works out (`live_parts`), and are text while the cursor is at them. See docs/How WYSIWYG mode
// works.rana.

import { EditorView, Decoration, ViewPlugin, WidgetType, keymap } from '@codemirror/view';
import { Prec, StateEffect, StateField } from '@codemirror/state';
import { language, syntaxTree } from '@codemirror/language';
import { NodeProp } from '@lezer/common';
import { getCM } from '@replit/codemirror-vim';
import { coquiMarkup } from './lang/language.js';
import { drawnCall } from './lang/thumbnails.js';
import { barePrefix, listPrefix, schemeOpenAt } from './wysiwyg.js';

/** What is typed for a character the keyboard has not, as the parser reads it. (An `&name;` is the backend's to read.) */
const GLYPHS = { '...': '…', '--': '—', '->': '→', '<-': '←' };

/** How many characters of mark open and close each format. */
const FORMATS = { Strong: 2, Underline: 2, Emphasis: 1, Strike: 1, Subscript: 2, Superscript: 2, InlineCode: 1 };

// ---- what is not marks ------------------------------------------------------------------------------------------------

/**
 * The lines the parser reads as code or math and the editor's grammar does not know of: fences, and `$$` blocks. Each is
 * `{ from, to }` over whole lines, in order. A fence that is never closed runs to the end; a `$$` that is not is text, and
 * so is what looks like either in the body of a tag that is read as it is written.
 */
export function rawBlocks(doc) {
  const out = [];
  for (let n = 1; n <= doc.lines; n++) {
    const first = doc.line(n);
    const end = verbatimEnd(doc, n);
    if (end > n) {
      n = end - 1; // (what follows its closing tag is on the last line)
      continue;
    }
    const text = first.text.replace(/^[\s>]*/, '');
    const fence = /^(`{3,})[^`]*$/.exec(text);
    const closes = fence
      ? (s) => new RegExp(`^[\\s>]*\`{${fence[1].length},}\\s*$`).test(s)
      : text.startsWith('$$') ? (s) => s.trim() === '$$' : null;
    if (!closes) continue;
    let last = null;
    if (!fence && text.trim().length > 4 && text.trim().endsWith('$$')) last = first;
    for (let m = n + 1; !last && m <= doc.lines; m++) if (closes(doc.line(m).text)) last = doc.line(m);
    if (!last && fence) last = doc.line(doc.lines);
    if (!last) continue;
    out.push({ from: first.from, to: last.to });
    n = last.number;
  }
  return out;
}

/** The line that ends the `<code>`, `<script>`, `<math>` or `<pre>` that starts the line `n`, whose body is read as it is written; `n` when none does. */
function verbatimEnd(doc, n) {
  const name = /^\s*<(code|script|math|pre)(?=[\s>])/.exec(doc.line(n).text)?.[1];
  if (!name) return n;
  for (let m = n; m <= doc.lines; m++) if (new RegExp(`</${name}\\s*>|^\\s*<${name}\\b[^>]*/>`).test(doc.line(m).text)) return m;
  return n;
}

/** The note was only just unlocked: it is all drawn, as it was read, until the cursor is moved or something is written. */
const untouched = StateEffect.define();
const untouchedField = StateField.define({
  create: () => false,
  update: (value, tr) => (tr.effects.some((e) => e.is(untouched)) ? true : value && !tr.docChanged && !tr.selection),
});

const rawField = StateField.define({
  create: (state) => rawBlocks(state.doc),
  update: (value, tr) => (tr.docChanged ? rawBlocks(tr.state.doc) : value),
});

/** How long the math that starts `text` is, dollars and all; 0 when it is not math. (As the parser reads it: `dollar_math`.) */
function mathLength(text) {
  if (text.startsWith('$$')) {
    const close = text.indexOf('$$', 2);
    return close > 0 && text.slice(2, close).trim() ? close + 2 : 0;
  }
  if (!/^\$[^\s$]/.test(text)) return 0;
  for (let i = 1; i < text.length; i++) {
    if (text[i] === '\\') i++;
    else if (text[i] === '$') return /\s/.test(text[i - 1]) || /\d/.test(text[i + 1] ?? '') ? 0 : i + 1;
  }
  return 0;
}

/** Where the math of a line is, as `[from, to]` in its text: `$...$` and `$$...$$`, not in code or after a backslash. */
export function mathIn(text) {
  const out = [];
  if (!text.includes('$')) return out;
  for (let i = 0; i < text.length; i++) {
    if (text[i] === '\\') i++;
    else if (text[i] === '`') i = Math.max(i, text.indexOf('`', i + 1));
    else if (text[i] === '$') {
      const n = mathLength(text.slice(i));
      if (n) out.push([i, i + n]);
      if (n) i += n - 1;
      else if (text[i + 1] === '$') i++;
    }
  }
  return out;
}

/** Whether `pos` is in math on its line: what looks like a mark or an escape there is TeX. */
const inMath = (line, pos) => mathIn(line.text).some(([a, b]) => pos >= line.from + a && pos < line.from + b);

// ---- tables -----------------------------------------------------------------------------------------------------------

/** The cells of a row: its text without the outer bars, split at each bar that is not escaped, in code, a link or a `{{...}}`. */
function cellsOf(text) {
  const row = text.trim().replace(/^\|/, '');
  const cells = [''];
  for (const [bit] of row.matchAll(/\\[^]|`[^`]*`|\[\[[^\[\]\n]*\]\]|\{\{.*?\}\}|[^]/g)) {
    if (bit === '|') cells.push('');
    else cells[cells.length - 1] += bit;
  }
  if (cells.length > 1 && !cells.at(-1)) cells.pop();
  return cells;
}
const hasBar = (text) => text.replace(/\\[^]|`[^`]*`|\[\[[^\[\]\n]*\]\]|\{\{.*?\}\}/g, '').includes('|');
const isSeparator = (text) => hasBar(text) && cellsOf(text).every((c) => /^:?-+:?$/.test(c.trim()));

/** A line another block starts, though it has a bar in it. */
const NOT_ROW = /^\s*(#{1,6} |>|`{3}|\$\$|[*+]+[ \t]|::?[ \t]|<)/;

/** The tables of a note, as `{ from, to }` over whole lines: from a line that starts with a bar, or one with a separator row under it. */
export function tablesIn(doc) {
  const out = [];
  const raw = rawBlocks(doc);
  for (let n = 1; n <= doc.lines; n++) {
    const first = doc.line(n);
    const inside = raw.find((r) => r.from <= first.from && first.from <= r.to);
    const end = inside ? doc.lineAt(inside.to).number : verbatimEnd(doc, n);
    if (inside || end > n) {
      n = end;
      continue;
    }
    if (!first.text.includes('|')) continue;
    const barred = first.text.trimStart().startsWith('|');
    if (!barred && (NOT_ROW.test(first.text) || !hasBar(first.text) || n === doc.lines || !isSeparator(doc.line(n + 1).text))) continue;
    let last = first;
    while (last.number < doc.lines && hasBar(doc.line(last.number + 1).text)) last = doc.line(last.number + 1);
    out.push({ from: first.from, to: last.to });
    n = last.number;
  }
  return out;
}

// ---- lists ------------------------------------------------------------------------------------------------------------

/** A line that ends the list above it without a blank line: another block. */
const OTHER_BLOCK = /^\s*(#{1,6} |>|---$|\||`{3}|\$\$|::?[ \t])/;

/**
 * The items of the list the line `number` is in, by line number: `{ depth, ordinal }`, with `ordinal` null for a bullet.
 * They are counted as the parser nests them: an item goes one level deeper than the one before it at most.
 */
export function listItems(doc, number) {
  const inList = (n) => n >= 1 && n <= doc.lines && doc.line(n).text.trim() !== '' && !OTHER_BLOCK.test(doc.line(n).text);
  let first = number;
  while (inList(first - 1)) first--;
  const items = new Map();
  const counts = []; // the item last seen at each level: its mark, and how many of it so far
  for (let n = first; inList(n); n++) {
    const p = listPrefix(doc.line(n).text);
    if (!p) continue;
    const depth = Math.min(p.chain.length, counts.length + 1);
    counts.length = depth;
    const mark = p.chain[depth - 1];
    const before = counts[depth - 1];
    counts[depth - 1] = { mark, count: before?.mark === mark ? before.count + 1 : 1 };
    items.set(n, { depth, ordinal: mark === '+' ? counts[depth - 1].count : null });
  }
  return items;
}

// ---- reading the note -------------------------------------------------------------------------------------------------

// the rows of a table keep their marks, so that its columns stay lined up
const isRow = (line) => line.text.trimStart().startsWith('|');

const touches = (state, from, to) => !state.field(untouchedField, false) && state.selection.ranges.some((r) => r.from <= to && r.to >= from);

/**
 * Call `enter(name, from, to)` for each node of the note between `from` and `to`; false from it skips what is inside. The
 * inside of a format is a parse of its own, mounted in the note's, and is read with it.
 */
function walkNote(root, from, to, enter) {
  const walk = (tree, offset) =>
    tree.iterate({
      from: from - offset,
      to: to - offset,
      enter(n) {
        const into = enter(n.name, offset + n.from, offset + n.to);
        const mounted = n.tree?.prop(NodeProp.mounted);
        if (mounted?.overlay && FORMATS[n.name]) walk(mounted.tree, offset + n.from + mounted.overlay[0].from);
        return into !== false && !['Code', 'Script', 'Math', 'InlineScript'].includes(n.name);
      },
    });
  walk(root, 0);
}

/** The label, the target, and where the label is, of the `[[Label|Target]]` or `[[Target]]` that starts at `from`. */
function readLink(text, from) {
  const bar = text.indexOf('|');
  const target = text.slice(bar < 0 ? 2 : bar + 1, -2).trim();
  return { target, from: from + 2, to: from + (bar < 0 ? text.length - 2 : bar) };
}

/**
 * What live mode draws between `from` and `to`, each a plain object:
 *   { type: 'hide', from, to }           marks not shown
 *   { type: 'item', from, to, ordinal, done }  a list item's marks, drawn as its bullet, number or box (`done` null: no box)
 *   { type: 'link', from, to, target }   a link's label
 *   { type: 'mono', from, to }           code in a line
 *   { type: 'format', from, to, name }   a bold, italic, underlined, struck, subscript or superscript span, marks and all
 *   { type: 'glyph', from, to, text }    `...`, `--` or an arrow, drawn as the character it is read as
 *   { type: 'line', from, class, depth } how a whole line looks
 * Marks the selection touches are left as text.
 */
export function liveMarks(state, from = 0, to = state.doc.length) {
  const { doc } = state;
  const raw = state.field(rawField, false) ?? rawBlocks(doc);
  const out = [];
  const seen = new Set();
  const lists = new Map();
  const touched = (a, b) => touches(state, a, b);
  const isRaw = (pos) => raw.some((r) => r.from <= pos && pos <= r.to);
  const hide = (a, b) => b > a && out.push({ type: 'hide', from: a, to: b });
  const line = (at, cls, depth) => out.push({ type: 'line', from: at, class: cls, ...(depth && { depth }) });
  const monoLines = (a, b) => {
    for (let l = doc.lineAt(a); ; l = doc.line(l.number + 1)) {
      line(l.from, 'cm-live-mono');
      if (l.to >= b || l.number === doc.lines) break;
    }
  };
  /** The end of the marks that end at `at`, with the one space that belongs to them. */
  const pastSpace = (at) => (/[ \t]/.test(doc.sliceString(at, at + 1)) ? at + 1 : at);

  for (const r of raw) if (r.from <= to && r.to >= from) monoLines(Math.max(r.from, from), Math.min(r.to, to));

  const enter = (name, a, b) => {
    if (seen.has(`${name}${a}`)) return;
    seen.add(`${name}${a}`);
    if (isRaw(a)) return;
    const at = doc.lineAt(a);
    if (name === 'Code' || name === 'Script' || name === 'Math') return void (doc.lineAt(b).number > at.number ? monoLines(a, b) : out.push({ type: 'mono', from: a, to: b }));
    if (name === 'TableBar') return void (seen.has(`row${at.from}`) || (seen.add(`row${at.from}`), line(at.from, 'cm-live-mono')));
    if (name === 'HeadingMark') {
      line(at.from, `cm-live-h${b - a}`);
      if (!touched(at.from, at.to)) hide(a, pastSpace(b));
    } else if (name === 'QuoteMark') {
      if (!seen.has(`quote${at.from}`)) {
        seen.add(`quote${at.from}`);
        line(at.from, 'cm-live-quote', /^[ >]*/.exec(at.text)[0].replace(/ /g, '').length);
      }
      if (!touched(a, pastSpace(b))) hide(a, pastSpace(b));
    } else if (name === 'ListMark') {
      const p = listPrefix(at.text);
      if (!p) return;
      if (!lists.has(at.number)) for (const [n, item] of listItems(doc, at.number)) lists.set(n, item);
      const item = lists.get(at.number);
      if (!item) return;
      line(at.from, 'cm-live-item', item.depth);
      const end = at.from + p.length;
      if (!touched(at.from, end)) out.push({ type: 'item', from: at.from, to: end, ordinal: item.ordinal, done: p.box ? p.box !== '[ ]' : null });
    } else if (isRow(at) || inMath(at, a)) {
      return;
    } else if (name === 'Ellipsis' || name === 'Dash' || name === 'Arrow') {
      if (!touched(a, b)) out.push({ type: 'glyph', from: a, to: b, text: GLYPHS[doc.sliceString(a, b)] });
    } else if (name === 'InlineScript') {
      out.push({ type: 'mono', from: a, to: b });
    } else if (name === 'Escape') {
      if (!touched(a, b)) hide(a, a + 1);
    } else if (name === 'WikiLink') {
      if (touched(a, b)) return;
      const link = readLink(doc.sliceString(a, b), a);
      hide(a, link.from);
      if (link.to > link.from) out.push({ type: 'link', ...link });
      hide(link.to, b);
    } else if (FORMATS[name]) {
      const n = FORMATS[name];
      // two backticks with nothing between, or a span over a blank line, are not code to the parser
      if (name === 'InlineCode' && (b - a <= 2 || /\n[ \t]*\n/.test(doc.sliceString(a, b)))) return;
      if (name === 'InlineCode') out.push({ type: 'mono', from: a, to: b, code: true });
      else out.push({ type: 'format', from: a, to: b, name });
      if (touched(a, b)) return;
      hide(a, a + n);
      hide(b - n, b);
    }
  };

  walkNote(syntaxTree(state), from, to, (name, a, b) => void enter(name, a, b));

  // the bare marks Enter leaves are no item to the parser until a space follows; the line is set in as one from the start
  for (const { head } of state.selection.ranges) {
    const at = doc.lineAt(head);
    if (at.to < from || at.from > to || seen.has(`bare${at.from}`) || isRaw(at.from) || !touched(at.from, at.to)) continue;
    seen.add(`bare${at.from}`);
    const p = barePrefix(state, at);
    const above = p && [...listItems(doc, at.number)].filter(([n]) => n < at.number).at(-1);
    if (above) line(at.from, 'cm-live-item', Math.min(p.chain.length, above[1].depth + 1));
  }
  return out;
}

const VOID = new Set(['image', 'audio', 'video', 'input', 'hr', 'br', 'interstitial-log']);

/**
 * The parts of the note that are drawn as what they show, in order: `{ from, to, text, kind }`, with `kind` one of `script`
 * (an `@(...)`, a `{{...}}` or an `<image/>`), `table`, `math`, `code`, `rule`, `entity` (`&darr;`) and `tag`. A tag is one with its body, and
 * one in another is a piece of it; the rest may be in a tag, and are drawn by themselves while the cursor is in it.
 */
export function partsIn(state) {
  const { doc } = state;
  const closed = []; // what is read as it is written, where nothing else starts
  const scripts = [];
  const rules = [];
  const entities = [];
  const tags = []; // each opening and closing tag, and each tag with a verbatim body
  const seen = new Set();
  const raw = state.field(rawField, false) ?? rawBlocks(doc);
  const tables = tablesIn(doc);
  // the editor's grammar does not know a fence, and a tag or a backtick left open in one, or in a cell, would run on past
  // it: the rest is read with those blank
  let text = doc.toString();
  for (const { from, to } of [...raw, ...tables]) text = text.slice(0, from) + text.slice(from, to).replace(/[^\n]/g, ' ') + text.slice(to);
  walkNote(coquiMarkup.parser.parse(text), 0, doc.length, (name, from, to) => {
    if (seen.has(`${name}${from}`)) return;
    seen.add(`${name}${from}`);
    if (['Code', 'Script', 'Math', 'Comment', 'InlineCode', 'InlineScript', 'Transclusion', 'WikiLink', 'Tag'].includes(name)) closed.push({ name, from, to });
    if (name === 'InlineScript' || name === 'Transclusion') scripts.push({ from, to });
    else if (name === 'Entity') entities.push({ from, to });
    else if (name === 'RuleMark') rules.push({ from, to });
    else if (name === 'Tag' || name === 'CloseTag' || name === 'Code' || name === 'Script' || name === 'Math') tags.push({ name, from, to });
  });
  const within = (list, at) => list.some((r) => r.from < at && at < r.to);
  const inRaw = (at) => raw.some((r) => r.from <= at && at <= r.to);
  const inTable = (at) => tables.some((t) => t.from <= at && at <= t.to);
  const free = (at) => !inRaw(at) && !inTable(at) && !inMath(doc.lineAt(at), at);

  const out = [];
  const add = (kind, { from, to }) => out.push({ from, to, text: doc.sliceString(from, to), kind });
  for (const p of scripts) if (free(p.from)) add('script', p);
  for (const p of rules) if (free(p.from)) add('rule', p);
  for (const p of entities) if (free(p.from) && !within(closed, p.from)) add('entity', p);
  for (const t of tables) if (!within(closed, t.from)) add('table', t);
  // (one in a quote has the quote's marks in it, and stays text)
  for (const r of raw) if (!within(closed, r.from) && !/^\s*>/.test(doc.lineAt(r.from).text)) add(doc.sliceString(r.from, r.to).trimStart().startsWith('$$') ? 'math' : 'code', r);
  for (let line = doc.line(1); ; line = doc.line(line.number + 1)) {
    for (const [a, b] of mathIn(line.text)) {
      const from = line.from + a;
      if (!inRaw(from) && !inTable(from) && !within(closed, from)) add('math', { from, to: line.from + b });
    }
    if (line.number === doc.lines) break;
  }

  // each tag with its closer: the nearest one before it of its name
  const open = [];
  const whole = [];
  for (const t of tags.sort((a, b) => a.from - b.from)) {
    if (!free(t.from)) continue;
    const text = doc.sliceString(t.from, t.to);
    const name = /^<\/?([A-Za-z][-\w]*)/.exec(text)?.[1];
    if (!name) continue;
    if (t.name === 'CloseTag') {
      const at = open.findLastIndex((o) => o.tag === name);
      if (at < 0) continue;
      whole.push({ from: open[at].from, to: t.to, tag: name });
      open.length = at;
    } else if (/\/>$/.test(text) || VOID.has(name)) whole.push({ from: t.from, to: t.to, tag: name });
    else if (t.name === 'Tag') open.push({ from: t.from, tag: name });
    else if (/<\/[A-Za-z]+\s*>$/.test(text)) whole.push({ from: t.from, to: t.to, tag: name });
  }
  let end = -1;
  for (const t of whole.sort((a, b) => a.from - b.from || b.to - a.to)) {
    const line = doc.lineAt(t.from);
    // over several lines it is a block, which starts its line; elsewhere the lines are pieces of a list, a quote or a paragraph
    if (t.to > line.to && doc.sliceString(line.from, t.from).trim() && t.tag !== 'image') continue;
    if (t.tag === 'image') add('script', t);
    else if (t.tag === 'code' || t.tag === 'math') add(t.tag, t);
    else if (t.from >= end) add('tag', t);
    end = Math.max(end, t.to);
  }
  return out.sort((a, b) => a.from - b.from || b.to - a.to);
}

/** Whether Scheme is being written at the cursor: in an `@(`, closed or not, or in a `<script>`. */
export function writingScheme(state) {
  const { head } = state.selection.main;
  if (schemeOpenAt(state, head) !== null) return true;
  for (let n = syntaxTree(state).resolveInner(head, -1); n; n = n.parent) if (n.name === 'Script') return true;
  return false;
}

/** The change that ticks the box of the task on the line at `pos`, or unticks it. Null when the line has none. */
export function toggleTask(state, pos) {
  const line = state.doc.lineAt(pos);
  const p = listPrefix(line.text);
  if (!p?.box) return null;
  const at = line.from + line.text.indexOf('[') + 1;
  return { changes: { from: at, to: at + 1, insert: p.box === '[ ]' ? 'x' : ' ' }, userEvent: 'input' };
}

// ---- drawing it -------------------------------------------------------------------------------------------------------

class ItemWidget extends WidgetType {
  constructor(ordinal, done) {
    super();
    this.ordinal = ordinal;
    this.done = done;
  }
  eq(other) {
    return other.ordinal === this.ordinal && other.done === this.done;
  }
  toDOM(view) {
    const mark = document.createElement('span');
    mark.className = 'cm-live-bullet';
    if (this.ordinal !== null) mark.append(`${this.ordinal}.${this.done === null ? '' : ' '}`);
    else if (this.done === null) mark.append('•');
    if (this.done === null) return mark;
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.checked = this.done;
    box.tabIndex = -1;
    box.setAttribute('aria-label', 'Done');
    box.addEventListener('mousedown', (e) => e.preventDefault()); // the cursor stays where the writing is
    box.addEventListener('click', (e) => {
      e.preventDefault(); // the text says whether it is ticked
      const change = view.state.readOnly ? null : toggleTask(view.state, view.posAtDOM(mark));
      if (change) view.dispatch(change);
    });
    mark.append(box);
    return mark;
  }
  ignoreEvent(e) {
    return e.target?.localName === 'input';
  }
}

class GlyphWidget extends WidgetType {
  constructor(text) {
    super();
    this.text = text;
  }
  eq(other) {
    return other.text === this.text;
  }
  toDOM() {
    const glyph = document.createElement('span');
    glyph.className = 'cm-live-glyph';
    glyph.textContent = this.text;
    return glyph;
  }
  ignoreEvent() {
    return false;
  }
}

const hidden = Decoration.replace({});

function decorationOf(m) {
  if (m.type === 'hide') return hidden.range(m.from, m.to);
  if (m.type === 'item') return Decoration.replace({ widget: new ItemWidget(m.ordinal, m.done) }).range(m.from, m.to);
  if (m.type === 'glyph') return Decoration.replace({ widget: new GlyphWidget(m.text) }).range(m.from, m.to);
  if (m.type === 'link') return Decoration.mark({ class: 'cm-live-link', attributes: { 'data-live-target': m.target, title: `${m.target} (Alt-click to edit)` } }).range(m.from, m.to);
  // (the editor's highlighting colours a format's marks and not what is between them, which is a parse of its own)
  if (m.type === 'format') return Decoration.mark({ class: `cm-live-${m.name.toLowerCase()}` }).range(m.from, m.to);
  if (m.type === 'mono') return Decoration.mark({ class: m.code ? 'cm-live-mono cm-live-code' : 'cm-live-mono' }).range(m.from, m.to);
  return Decoration.line({ class: m.class, attributes: m.depth ? { style: `--live-depth: ${m.depth}` } : undefined }).range(m.from);
}

/**
 * The room the page puts between two blocks, as a CSS length: what its styles (theme-base.css) leave under a block
 * and over the next, whichever is more. A block is `heading1`..`heading6`, `list`, `quote`, `table`, `code`, `rule`, `terms` or `text`.
 */
const HEADING_SIZES = [1.6, 1.3, 1.1, 1, 1, 1];
const MARGINS = { quote: 1, table: 1, rule: 1.5, terms: 1 };
export function gapBetween(a, b) {
  const size = (kind) => HEADING_SIZES[Number(kind.slice(7)) - 1] ?? 1;
  const isHeading = (kind) => kind.startsWith('heading');
  const under = isHeading(a) ? 0.2 * size(a) : a === 'text' && b === 'list' ? 0.2 : MARGINS[a] ?? 0.7;
  const over = isHeading(b) ? (isHeading(a) ? 0.45 : 1) * size(b) : b === 'list' ? 0.2 : b === 'text' && isHeading(a) ? 0 : MARGINS[b] ?? 0.7;
  const most = `${+Math.max(under, over).toFixed(3)}em`;
  // around code it is an em of the code's own size
  return a === 'code' || b === 'code' ? `max(${most}, var(--font-mono-size, 1rem))` : most;
}

const known = new WeakMap(); // the blocks of a text, by the text: they are asked for at every drawing

/**
 * The blocks of the note as the parser has them, `{ first, last, kind }` by line number, in order. They need no blank line
 * between them: a heading and a rule are always blocks of their own, and text goes on the list item or definition above it.
 * `spans` are the tags and scripts that are blocks (`{ from, to }`), which only the backend knows.
 */
export function blocksIn(state, spans = []) {
  const { doc } = state;
  const had = known.get(doc);
  if (had?.spans === spans) return had.blocks;
  const whole = [
    ...(state.field(rawField, false) ?? rawBlocks(doc)).map((b) => ({ ...b, kind: doc.sliceString(b.from, b.to).trimStart().startsWith('$$') ? 'text' : 'code' })),
    ...tablesIn(doc).map((b) => ({ ...b, kind: 'table' })),
    ...spans.map((b) => ({ from: b.from, to: b.to, kind: 'text' })),
  ].sort((a, b) => a.from - b.from || b.to - a.to);
  const blocks = [];
  let next = 0;
  let open = null; // the block a line may go on: none after a blank line, a heading or a rule
  for (let n = 1; n <= doc.lines; n++) {
    const line = doc.line(n);
    while (next < whole.length && whole[next].from < line.from) next++;
    // (one in a quote is the quote's)
    const at = next < whole.length && whole[next].from <= line.to && !/^\s*>/.test(line.text) ? whole[next] : null;
    if (at) {
      const last = doc.lineAt(at.to).number;
      blocks.push({ first: n, last, kind: at.kind });
      open = null;
      n = last;
      continue;
    }
    if (!line.text.trim()) {
      open = null;
      continue;
    }
    const heading = /^\s*(#{1,6})\s/.exec(line.text);
    const item = listPrefix(line.text);
    const kind = heading ? `heading${heading[1].length}` : /^---\s*$/.test(line.text) ? 'rule' : /^\s*>/.test(line.text) ? 'quote' : /^\s*::?[ \t]/.test(line.text) ? 'terms' : item ? 'list' : 'text';
    const goesOn = open && (kind === 'text' ? open.kind !== 'quote' : kind === open.kind && !(item?.chain.length === 1 && item.chain[0] !== open.mark));
    if (goesOn) open.last = n;
    else {
      open = { first: n, last: n, kind, ...(item && { mark: item.chain[0] }) };
      blocks.push(open);
      if (heading || kind === 'rule') open = null;
    }
  }
  known.set(doc, { spans, blocks });
  return blocks;
}

/** Where one block follows another with no blank line between them, and the page's room there: `{ from, size }`, `from` the start of the second. */
export function seamsIn(state, spans) {
  const blocks = blocksIn(state, spans);
  return blocks.flatMap((b, i) => (i && blocks[i - 1].last + 1 === b.first ? [{ from: state.doc.line(b.first).from, size: gapBetween(blocks[i - 1].kind, b.kind) }] : []));
}

/**
 * The blank lines between blocks, as the page's room between them, so that nothing moves when a note is unlocked: `{ from,
 * size }`, the size a CSS length. One the cursor is on is a whole line, to be written in.
 */
export function gapsIn(state, from, to, spans) {
  const { doc } = state;
  const out = [];
  const blocks = blocksIn(state, spans);
  let b = 0; // the first block that ends after the blank lines
  let n = doc.lineAt(from).number;
  const end = doc.lineAt(to).number;
  while (n > 1 && !doc.line(n).text.trim()) n--;
  for (; n <= end; n++) {
    if (doc.line(n).text.trim()) continue;
    const first = n;
    while (n < doc.lines && !doc.line(n + 1).text.trim()) n++;
    if (first === 1 || n === doc.lines) continue; // before the first block, or after the last
    while (b < blocks.length && blocks[b].last < first) b++;
    if (!b || !blocks[b] || blocks[b].first < first) continue; // in a block: a blank line of code
    const whole = gapBetween(blocks[b - 1].kind, blocks[b].kind);
    const size = n > first ? `calc(${whole} / ${n - first + 1})` : whole;
    for (let i = first; i <= n; i++) if (!touches(state, doc.line(i).from, doc.line(i).to)) out.push({ from: doc.line(i).from, size });
  }
  return out;
}

/** The mouse button came up: what the selection touches now is text. */
const settled = StateEffect.define();

/** What the parts of the note show now, as the backend said: a list of `{ from, to, text, html, block }`. */
export const setParts = StateEffect.define();

/** What a part takes the place of when it is drawn: its lines, when it is a block and has them to itself (`lines`), or its text. */
function placeOf(state, p) {
  const first = state.doc.lineAt(p.from);
  const last = state.doc.lineAt(p.to);
  const lines = p.block && !state.sliceDoc(first.from, p.from).trim() && !state.sliceDoc(p.to, last.to).trim();
  return lines ? { from: first.from, to: last.to, lines } : { from: p.from, to: p.to, lines };
}

/** The parts that are drawn, in order: they show something, the selection is not at them, and they are not in one that is drawn. */
function drawnOf(state, parts) {
  const out = [];
  let end = -1;
  for (const p of parts) {
    if (p.from < end || !p.html.trim()) continue;
    const { from, to } = placeOf(state, p);
    if (touches(state, from, to)) continue;
    out.push(p);
    end = to;
  }
  return out;
}

/**
 * Vim moves by lines (`j`, `3k`, `dj`), but goes on to the next line that shows, as past a fold: over a drawn part, `dj`
 * would delete the line after it too. Here a line that is drawn over is a line. Returns what undoes it.
 */
function countDrawnLines(view, partsOf) {
  const cm = getCM(view);
  if (!cm) return () => {};
  const usual = cm.findPosV;
  cm.findPosV = function findPosV(start, amount, unit, goal) {
    const pos = usual.call(this, start, amount, unit, goal);
    const line = start.line + amount;
    if (unit !== 'line' || (amount > 0 ? pos.line <= line : pos.line >= line)) return pos;
    const { state } = view;
    const drawn = drawnOf(state, partsOf(state));
    const over = (n) => n >= 1 && n <= state.doc.lines && (!state.doc.line(n).text.trim() || drawn.some((p) => state.doc.lineAt(p.from).number <= n && n <= state.doc.lineAt(p.to).number));
    const [low, high] = amount > 0 ? [start.line + 1, pos.line - 1] : [pos.line + 1, start.line - 1];
    for (let n = low; n <= high; n++) if (over(n + 1)) return Object.assign(Object.create(Object.getPrototypeOf(pos)), { line, ch: Math.min(start.ch, state.doc.line(line + 1).length) });
    return pos;
  };
  return () => {
    delete cm.findPosV; // the one of its class again
  };
}

/** Where the cursor goes when `target`, in what the part `p` is drawn as, is clicked: the cell of a table, or in the body. */
export function openAt(state, p, target) {
  const { doc } = state;
  const first = doc.lineAt(p.from);
  const cell = p.kind === 'table' ? target?.closest?.('td, th') : null;
  if (cell) {
    const row = cell.parentElement;
    const rows = [...row.closest('table').querySelectorAll('tr')];
    const n = rows.indexOf(row);
    // the separator is a line of the text and no row of the page
    const line = doc.line(Math.min(first.number + n + (n > 0 && row.parentElement.localName !== 'thead' && rows[0].parentElement.localName === 'thead' ? 1 : 0), doc.lineAt(p.to).number));
    const before = cellsOf(line.text).slice(0, [...row.children].indexOf(cell)).reduce((sum, c) => sum + c.length + 1, 0);
    const start = line.text.length - line.text.trimStart().replace(/^\|/, '').length + before;
    return line.from + Math.min(start + /^\s?/.exec(line.text.slice(start))[0].length, line.text.length);
  }
  if (p.to > first.to && p.kind !== 'table' && p.kind !== 'script') return doc.line(first.number + 1).from;
  return Math.min(p.from + (p.kind === 'math' && !p.text.startsWith('$$') && p.text[0] === '$' ? 1 : 2), p.to);
}

/** The page's room over a block that follows another with no blank line between, where the block is text. */
class SeamWidget extends WidgetType {
  constructor(size) {
    super();
    this.size = size;
  }
  eq(other) {
    return other.size === this.size;
  }
  toDOM() {
    const room = document.createElement('div');
    room.className = 'cm-live-seam';
    room.style.height = this.size;
    return room;
  }
}

/**
 * The decorations of the parts: a block that has its lines to itself takes their place, and anything else is in its line.
 * With them the room at the `seams`: a part that takes the place of its lines has it in itself, as nothing can stand before it.
 */
function drawParts(state, parts, seams, widget) {
  const out = [];
  const rooms = new Map(seams.map((s) => [s.from, s.size]));
  for (const p of drawnOf(state, parts)) {
    const { from, to, lines } = placeOf(state, p);
    out.push(Decoration.replace({ widget: widget(p, lines, lines ? rooms.get(from) : undefined), ...(lines && { block: true }) }).range(from, to));
    if (lines) rooms.delete(from);
  }
  for (const [from, size] of rooms) out.push(Decoration.widget({ widget: new SeamWidget(size), block: true, side: -1 }).range(from));
  return Decoration.set(out, true);
}

/** The parts and how they are drawn. (They are a field and not a plugin's, since a part may be lines and may be a block.) */
export function partsField(widget = () => undefined, seamed = () => false) {
  const drawn = (state, parts, spans) => ({ parts, spans, deco: drawParts(state, parts, seamed(state) ? seamsIn(state, spans) : [], widget) });
  return StateField.define({
    create: (state) => drawn(state, [], []),
    update(value, tr) {
      let { parts, spans } = value;
      if (tr.docChanged) {
        // a part goes along with the text around it, and is drawn as it was until its own text changes. One the change
        // touches, at an edge too, is text until the backend says what it is now: what is typed at its end may be more
        // of it (a row under a table), and the old drawing would stand beside it, the cursor just past what it covered
        parts = parts
          .filter((p) => !tr.changes.touchesRange(p.from, p.to))
          .map((p) => ({ ...p, from: tr.changes.mapPos(p.from, 1), to: tr.changes.mapPos(p.to, -1) }))
          .filter((p) => p.to > p.from && tr.state.sliceDoc(p.from, p.to) === p.text);
        // a tag being written in is a block all the while, so the room around it does not come and go
        spans = spans.map((b) => ({ from: tr.changes.mapPos(b.from, 1), to: tr.changes.mapPos(b.to, -1) })).filter((b) => b.to > b.from);
      }
      const told = tr.effects.find((e) => e.is(setParts));
      if (told) {
        parts = told.value;
        spans = parts.filter((p) => p.block && (p.kind === 'tag' || p.kind === 'script') && placeOf(tr.state, p).lines);
      }
      const over = told || tr.effects.some((e) => e.is(settled) || e.is(untouched));
      if (!tr.docChanged && !tr.reconfigured && !over && (!tr.selection || tr.isUserEvent('select.pointer'))) return value;
      return drawn(tr.state, parts, spans);
    },
    provide: (f) => EditorView.decorations.from(f, (value) => value.deco),
  });
}

// a theme that comes and goes with live mode has the editor measure its lines anew: they are of another font and height
const measured = EditorView.theme({});

const settlers = new WeakMap(); // how to wait for what an editor in live mode draws

/** Draw the note as it is read, whole, its cursor touching nothing yet. Resolves once what its parts show is drawn too. */
export async function drawWhole(view) {
  const settle = settlers.get(view);
  if (!settle) return;
  view.dispatch({ effects: untouched.of(null) });
  await settle();
}

/**
 * Live mode, for a note written in Rana (in any other it does nothing). `follow(target)` opens a link that is clicked.
 * `show(text, ranges)` asks what the parts at those ranges of the text show, and `about()` says which note it is of;
 * `decorate(el)` finishes what is drawn, as the view does.
 */
export function live({ follow, show, about = () => '', decorate }) {
  const isRana = (state) => state.facet(language) === coquiMarkup;

  const plugin = ViewPlugin.fromClass(
    class {
      constructor(view) {
        this.view = view;
        this.press = null; // the mouse button is down: where, and on which link
        this.decorations = this.draw(view);
        this.release = (e) => this.up(e);
        this.doc = view.dom.ownerDocument;
        this.doc.addEventListener('mouseup', this.release);
      }
      update(u) {
        const over = u.transactions.some((tr) => tr.effects.some((e) => e.is(settled) || e.is(setParts) || e.is(untouched)));
        // while a selection is dragged the marks stay as they are, so that the text does not move under the pointer
        if (this.press && !u.docChanged && !u.viewportChanged && !over) return;
        if (over || u.docChanged || u.selectionSet || u.viewportChanged || syntaxTree(u.startState) !== syntaxTree(u.state)) this.decorations = this.draw(u.view);
      }
      draw(view) {
        if (!isRana(view.state)) return Decoration.none;
        const seen = new Set();
        const marks = [];
        for (const { from, to } of view.visibleRanges) {
          for (const m of liveMarks(view.state, from, to)) {
            const key = `${m.type} ${m.from} ${m.class ?? m.to}`; // two ranges may share a node
            if (!seen.has(key)) seen.add(key), marks.push(decorationOf(m));
          }
          for (const g of gapsIn(view.state, from, to, view.state.field(parts, false)?.spans)) {
            const key = `gap ${g.from}`;
            if (!seen.has(key)) seen.add(key), marks.push(Decoration.line({ class: 'cm-live-gap', attributes: { style: `--live-gap: ${g.size}` } }).range(g.from));
          }
        }
        return Decoration.set(marks, true);
      }
      down(e) {
        if (e.button !== 0) return;
        const link = e.altKey ? null : e.target.closest?.('[data-live-target]');
        this.press = { x: e.clientX, y: e.clientY, target: link?.dataset.liveTarget ?? null };
      }
      up(e) {
        const press = this.press;
        if (!press) return;
        this.press = null;
        const still = Math.hypot(e.clientX - press.x, e.clientY - press.y) < 4;
        const plain = !e.shiftKey && !e.altKey;
        // after the editor's own handling of the button, which sets the selection
        setTimeout(() => {
          if (this.gone) return;
          this.view.dispatch({ effects: settled.of(null) });
          if (still && plain && press.target && this.view.state.selection.main.empty) follow(press.target);
        });
      }
      destroy() {
        this.gone = true;
        this.doc.removeEventListener('mouseup', this.release);
      }
    },
    {
      decorations: (v) => v.decorations,
      eventHandlers: {
        mousedown(e) {
          this.down(e);
        },
      },
    },
  );

  class PartWidget extends WidgetType {
    constructor(html, block, room) {
      super();
      this.room = room; // over it, when it follows another block with no blank line between
      this.html = html;
      this.block = block;
    }
    eq(other) {
      return other.html === this.html && other.block === this.block && other.room === this.room;
    }
    toDOM(view) {
      const el = document.createElement(this.block ? 'div' : 'span');
      el.className = `cm-live-part ${this.block ? 'cm-live-part-block' : ''} wysiwyg-page note-body`;
      if (this.room) el.style.borderTop = `${this.room} solid transparent`;
      el.innerHTML = this.html; // the app's own page, built from nodes
      decorate?.(el);
      // a picture has its height once it is there, and a callout another when it is unfolded
      for (const type of ['load', 'toggle']) el.addEventListener(type, () => view.requestMeasure(), true);
      const own = (e) => e.target.closest?.('summary, audio, video');
      el.addEventListener('mousedown', (e) => {
        if (e.button === 0 && !own(e)) e.preventDefault();
      });
      el.addEventListener('click', (e) => {
        if (own(e)) return;
        const link = e.altKey ? null : e.target.closest?.('a[data-target], a[href]');
        if (link?.dataset.target) return e.preventDefault(), follow(link.dataset.target);
        if (link) return; // to the web: the page has the one place those are opened
        // anywhere else it is opened to be written: its text, with the cursor in it
        e.preventDefault();
        const at = view.posAtDOM(el);
        const p = drawnOf(view.state, view.state.field(parts).parts).find((q) => q.from >= at && !view.state.sliceDoc(at, q.from).trim());
        if (!p) return;
        view.dispatch({ selection: { anchor: openAt(view.state, p, e.target) }, scrollIntoView: true });
        view.focus();
      });
      return el;
    }
    ignoreEvent() {
      return true;
    }
  }
  const parts = partsField((p, block, room) => new PartWidget(p.html, block, room), isRana);

  // Asks what the parts show, once the writing pauses. Nothing runs while Scheme is being written: what it was goes on
  // being shown, and it is asked again when the cursor leaves it.
  const asker = ViewPlugin.fromClass(
    class {
      constructor(view) {
        this.view = view;
        this.uncount = countDrawnLines(view, (state) => state.field(parts, false)?.parts ?? []);
        this.asked = null; // the note and the text last asked about
        this.told = null; // how many the backend knew, once it has said
        settlers.set(view, () => this.settle());
        this.schedule(0);
      }
      update(u) {
        if (u.docChanged) this.schedule(300);
        else if (u.selectionSet || syntaxTree(u.startState) !== syntaxTree(u.state)) this.schedule(60);
      }
      schedule(ms) {
        clearTimeout(this.timer);
        this.timer = setTimeout(() => void this.run(), ms);
      }
      /** Once everything in the text is drawn as it shows now. */
      async settle() {
        clearTimeout(this.timer);
        await this.run();
        await this.running;
      }
      run() {
        const asking = this.ask();
        return (this.running = this.running ? Promise.all([this.running, asking]).then(() => {}) : asking);
      }
      async ask() {
        const { view } = this;
        const { state } = view;
        if (!show || !isRana(state)) return;
        if (this.asked !== null && writingScheme(state)) return;
        // (a part that was taken out and put back, as by an undo, is gone from the field and is asked about again)
        const text = state.doc.toString();
        const key = `${about()}\n${text}`;
        if (key === this.asked && (this.told === null || state.field(parts).parts.length === this.told)) return;
        const found = partsIn(state);
        this.asked = key;
        this.told = null;
        let shown = [];
        try {
          if (found.length) shown = await show(text, found.map((p) => [p.from, p.to]));
        } catch {
          this.asked = ''; // asked again at the next change
          return;
        }
        if (this.gone || this.asked !== key) return;
        if (!view.state.doc.eq(state.doc)) return void (this.asked = ''); // it changed meanwhile, and is asked about again
        const now = found.flatMap((p, i) => (shown[i] ? [{ ...p, ...shown[i] }] : []));
        this.told = now.length;
        view.dispatch({ effects: setParts.of(now) });
      }
      destroy() {
        this.gone = true;
        settlers.delete(this.view);
        clearTimeout(this.timer);
        this.uncount();
      }
    },
  );
  const drawn = drawnCall.of((state, from) => {
    const { parts: all } = state.field(parts, false) ?? { parts: [] };
    return drawnOf(state, all).some((p) => p.from <= from && from < p.to);
  });

  // up and down go into a drawn block, where the editor would step over it
  const into = (forward) => (view) => {
    const { state } = view;
    const { head, empty } = state.selection.main;
    if (!empty || state.selection.ranges.length > 1) return false;
    const to = view.moveVertically(state.selection.main, forward).head;
    const passed = drawnOf(state, state.field(parts).parts).filter((p) => p.block && (forward ? p.from > head && p.to < to : p.to < head && p.from > to));
    // and a blank line, which is only as high as the page's gap, is a line too
    const next = state.doc.lineAt(head).number + (forward ? 1 : -1);
    const reached = state.doc.lineAt(to).number;
    if (next >= 1 && next <= state.doc.lines && (forward ? reached > next : reached < next) && !state.doc.line(next).text.trim()) {
      view.dispatch({ selection: { anchor: state.doc.line(next).from }, scrollIntoView: true, userEvent: 'select' });
      return true;
    }
    if (!passed.length) return false;
    view.dispatch({ selection: { anchor: forward ? passed[0].from : passed.at(-1).to }, scrollIntoView: true, userEvent: 'select' });
    return true;
  };
  const arrows = Prec.high(keymap.of([{ key: 'ArrowDown', run: into(true) }, { key: 'ArrowUp', run: into(false) }]));

  // (the parts come before the marks, so that one in bold text is drawn inside the bold)
  return [measured, untouchedField, rawField, Prec.high(parts), plugin, asker, drawn, arrows, EditorView.editorAttributes.of((view) => (isRana(view.state) ? { class: 'cm-live' } : null))];
}
