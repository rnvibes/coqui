// Capture groups of a search pattern, and the `$1` references to them in a replacement, found in the text as it is typed,
// so that an input can show them in colors (see `colorInput`) and a preview can show what each captured.
//
// The ways to read the text to find (the same as `Pattern` in src-tauri/src/batch.rs):
//   plain  the text as it is: no groups
//   glob   `*` and `?` stand for anything, and each is a group
//   regex  a regular expression: its own `(...)` and `(?<name>...)` are the groups

import { el } from './dom.js';

export const PATTERN_MODES = [
  ['glob', 'Glob'],
  ['regex', 'Regex'],
  ['plain', 'Plain'],
];

/** How many colors there are before they come round again. */
export const GROUP_COLORS = 6;

/**
 * The groups of `text` read as `mode`: `[{ index, start, end, name }]`, in the order their numbers go (a group's number is
 * where its `(` comes). `start`/`end` bound the group's own mark: a `*`, or the whole `( ... )`.
 */
export function groupsOf(mode, text) {
  const out = [];
  if (mode === 'glob') {
    for (let i = 0; i < text.length; i++) {
      if (text[i] === '*' || text[i] === '?') out.push({ index: out.length + 1, start: i, end: i + 1, name: '' });
    }
    return out;
  }
  if (mode !== 'regex') return out;
  const open = []; // groups still open: an entry for a group that is not captured, which only keeps the nesting straight
  let inClass = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === '\\') {
      i++;
      continue;
    }
    if (inClass) {
      if (c === ']') inClass = false;
      continue;
    }
    if (c === '[') {
      inClass = true;
      if (text[i + 1] === '^') i++;
      if (text[i + 1] === ']') i++; // a `]` first in a class is a letter
      continue;
    }
    if (c === '(') {
      let name = '';
      let captured = true;
      if (text[i + 1] === '?') {
        const named = /^\(\?(?:P?<([A-Za-z_][A-Za-z0-9_]*)>|'([A-Za-z_][A-Za-z0-9_]*)')/.exec(text.slice(i));
        if (named) name = named[1] || named[2];
        else captured = false; // (?:...) (?=...) (?i) and the rest
      }
      if (captured) {
        const g = { index: out.length + 1, start: i, end: text.length, name };
        out.push(g);
        open.push(g);
      } else {
        open.push(null);
      }
    } else if (c === ')') {
      const g = open.pop();
      if (g) g.end = i + 1;
    }
  }
  return out;
}

/**
 * The references in a replacement: `$1`, `${1}`, `${name}`, `$name`, as `[{ start, end, ref, group }]` where `group` is the
 * group of `groups` that it names, or null when there is none (a mistake). `$$` is a dollar, not a reference. A plain
 * replacement has no references.
 */
export function refsOf(mode, replacement, groups) {
  const out = [];
  if (mode === 'plain') return out;
  const re = /\$(?:(\$)|\{([^}]*)\}|([A-Za-z0-9_]+))/g;
  for (const m of replacement.matchAll(re)) {
    if (m[1]) continue;
    const ref = (m[2] ?? m[3]).trim();
    const group = /^\d+$/.test(ref) ? groups.find((g) => g.index === Number(ref)) : groups.find((g) => g.name && g.name === ref);
    out.push({ start: m.index, end: m.index + m[0].length, ref, group: group ?? null });
  }
  return out;
}

/** What is wrong with the replacement, if anything: the first reference to a group the pattern does not have. */
export function replacementProblem(mode, replacement, groups) {
  const bad = refsOf(mode, replacement, groups).find((r) => !r.group && r.ref !== '0');
  if (!bad) return '';
  if (/^\d+$/.test(bad.ref)) return `$${bad.ref}: the pattern has ${groups.length} group${groups.length === 1 ? '' : 's'}`;
  return `\${${bad.ref}}: the pattern has no group with that name`;
}

/** The class that gives group number `index` its color. */
export const colorClass = (index) => `pg-${((index - 1) % GROUP_COLORS) + 1}`;

/**
 * An input whose groups are drawn in color behind its text: the input is made see-through and set over a copy of its text,
 * of which only the backgrounds of the marked stretches show. `marks()` gives them as `[{ start, end, index, bad }]`,
 * and `paint()` draws them again (to be called when the text, or what the marks depend on, changes). Gives the element to
 * put on the page, in place of the input.
 */
export function colorInput(input, marks) {
  const wrap = el('div', '', { className: 'pg-wrap' });
  const mirror = el('div', '', { className: 'pg-mirror', ariaHidden: 'true' });
  input.classList.add('pg-input');
  wrap.append(mirror, input);
  function paint() {
    const cs = getComputedStyle(input);
    for (const k of ['fontFamily', 'fontSize', 'fontWeight', 'fontStyle', 'letterSpacing', 'lineHeight', 'paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft', 'borderTopWidth', 'borderLeftWidth']) mirror.style[k] = cs[k];
    const text = input.value;
    const parts = [];
    let at = 0;
    for (const m of marks().sort((a, b) => a.start - b.start)) {
      if (m.start < at || m.end <= m.start) continue; // inside one that is drawn already
      if (m.start > at) parts.push(document.createTextNode(text.slice(at, m.start)));
      parts.push(el('span', text.slice(m.start, m.end), { className: `pg-mark ${m.bad ? 'pg-bad' : colorClass(m.index)}` }));
      at = m.end;
    }
    parts.push(document.createTextNode(text.slice(at)));
    mirror.replaceChildren(...parts);
    mirror.scrollLeft = input.scrollLeft;
  }
  input.addEventListener('input', paint);
  input.addEventListener('focus', paint);
  input.addEventListener('scroll', () => { mirror.scrollLeft = input.scrollLeft; });
  // a keystroke can move the text under the caret before the scroll is told
  input.addEventListener('keyup', () => { mirror.scrollLeft = input.scrollLeft; });
  paint();
  return { el: wrap, paint };
}

/**
 * `text` with the stretches that each group captured in it colored, for the preview: `pattern` is a JavaScript regular
 * expression with the groups made from the same text (see `jsPattern`), or null when the text cannot be read.
 */
export function capturedSpans(re, text) {
  const out = [];
  if (!re) return [el('span', text)];
  let at = 0;
  const m = new RegExp(re.source, re.flags.includes('d') ? re.flags : `${re.flags}d`).exec(text);
  if (!m?.indices) return [document.createTextNode(text)];
  const groups = [];
  for (let i = 1; i < m.indices.length; i++) if (m.indices[i]) groups.push({ i, from: m.indices[i][0], to: m.indices[i][1] });
  groups.sort((a, b) => a.from - b.from || b.to - a.to);
  for (const g of groups) {
    if (g.from < at || g.to <= g.from) continue;
    if (g.from > at) out.push(document.createTextNode(text.slice(at, g.from)));
    out.push(el('span', text.slice(g.from, g.to), { className: `pg-mark ${colorClass(g.i)}` }));
    at = g.to;
  }
  out.push(document.createTextNode(text.slice(at)));
  return out;
}

/** A JavaScript regular expression for the text to find read as `mode`, for coloring what it captured; null if it is not one. */
export function jsPattern(mode, text, { caseSensitive = false } = {}) {
  if (!text) return null;
  const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  let src;
  if (mode === 'plain') src = esc(text);
  else if (mode === 'glob') src = [...text].map((c) => (c === '*' ? '(.*)' : c === '?' ? '(.)' : esc(c))).join('');
  else src = text.replace(/\(\?P</g, '(?<'); // a regex of the backend's, as far as JavaScript reads it alike
  try {
    return new RegExp(src, caseSensitive ? '' : 'i');
  } catch {
    return null;
  }
}
