import test from 'node:test';
import assert from 'node:assert/strict';
import { INLINE_FORMATS, formatTitle, isActive, toggleInline } from '../inline-format.js';
import { modelineText, countWords, scrollPercent, scrollLabel } from '../modeline.js';
import { DoubleEsc } from '../double-esc.js';
import { minimalChange } from '../prettify.js';
import { taskOf } from '../bound-value.js';
import { renderMath, MATH_OPTIONS } from '../math.js';
import { externalUrl } from '../links.js';
import { isBlankDraft } from '../draft.js';
import { readFileSync } from 'node:fs';
import { noteLabel } from '../sidebar.js';
import { boundValue, bindingOf } from '../bound-value.js';
import { CONTENT_TYPES, NOTE_TYPE, isMarkupType } from '../content-types.js';

const fmt = (id) => INLINE_FORMATS.find((f) => f.id === id);
const apply = (text, r) => {
  // changes all refer to the original text; apply from the end
  let out = text;
  for (const c of [...r.changes].sort((a, b) => b.from - a.from)) out = out.slice(0, c.from) + c.insert + out.slice(c.to);
  return out;
};

test('wraps a selection and takes the markers off again', () => {
  const text = 'a word here';
  const on = toggleInline(text, 2, 6, fmt('bold'));
  assert.equal(apply(text, on), 'a **word** here');
  assert.deepEqual(on.selection, { anchor: 4, head: 8 });
  const wrapped = 'a **word** here';
  assert.ok(isActive(wrapped, 4, 8, fmt('bold')));
  assert.equal(apply(wrapped, toggleInline(wrapped, 4, 8, fmt('bold'))), 'a word here');
});

test('takes markers off when they are inside the selection', () => {
  const text = 'a **word** here';
  assert.equal(apply(text, toggleInline(text, 2, 10, fmt('bold'))), 'a word here');
});

test('every format uses its own markers; an empty selection leaves the cursor between', () => {
  assert.deepEqual(INLINE_FORMATS.map((f) => f.open), ['**', '_', '__', '~', '`', '<small>', '<mark>', '<sub>', '<sup>', '<ins>']);
  const r = toggleInline('ab', 1, 1, fmt('italic'));
  assert.equal(apply('ab', r), 'a__b');
  assert.deepEqual(r.selection, { anchor: 2, head: 2 });
});

test('italic is not read as active inside an underline', () => {
  const text = 'a __word__ here';
  assert.equal(isActive(text, 4, 8, fmt('italic')), false);
  assert.ok(isActive(text, 4, 8, fmt('underline')));
});

test('the modeline shows mode, title, tags and scratch on the left', () => {
  const v = modelineText({ mode: 'view', title: 'Diazepam', tags: ['drug'], scratch: true, words: 1, scroll: 'Top' });
  assert.equal(v.left, 'VIEW ▸ Diazepam ▸ drug ▸ scratch');
  assert.equal(v.right, '1 word ◂ Top');
  const e = modelineText({ mode: 'insert', title: '', words: 163, line: 1, col: 2, lines: 22 });
  assert.equal(e.left, 'INSERT ▸ Untitled Note');
  assert.equal(e.right, '163 words ◂ Ln 1, Col 2 ◂ Top');
  assert.ok(modelineText({ mode: 'visual line' }).left.startsWith('V-LINE'));
});

test('word counts and scroll labels', () => {
  assert.equal(countWords('  one two\nthree '), 3);
  assert.equal(countWords(''), 0);
  assert.equal(scrollPercent(1, 1), 'All');
  assert.equal(scrollPercent(5, 10), '44%');
  assert.equal(scrollLabel(0, 500, 500), 'All');
  assert.equal(scrollLabel(0, 1000, 500), 'Top');
  assert.equal(scrollLabel(500, 1000, 500), 'Bot');
});

test('Esc Esc is a double click: a second Esc inside the window', () => {
  let t = 0;
  const esc = new DoubleEsc(400, () => t);
  t = 1000;
  assert.equal(esc.press(), false);
  t = 1300;
  assert.equal(esc.press(), true);
  // the double was consumed: the next Esc starts over
  t = 1350;
  assert.equal(esc.press(), false);
});

test('a slow second Esc is just a first one', () => {
  let t = 0;
  const esc = new DoubleEsc(400, () => t);
  t = 1000;
  assert.equal(esc.press(), false);
  t = 1500;
  assert.equal(esc.press(), false);
  t = 1700;
  assert.equal(esc.press(), true);
});

test('a promised note with only its title is still blank, so backing out leaves no row', () => {
  const draft = { title: 'Dose table', content: '', tags: [], fields: [] };
  assert.equal(isBlankDraft(draft, 'Dose table'), true);
  assert.equal(isBlankDraft({ ...draft, content: 'x' }, 'Dose table'), false);
  assert.equal(isBlankDraft({ ...draft, tags: ['t'] }, 'Dose table'), false);
  // a title the writer typed is not the promise
  assert.equal(isBlankDraft({ ...draft, title: 'Other' }, 'Dose table'), false);
  assert.equal(isBlankDraft(draft, null), false);
});

test('the editor offers exactly the content types the backend can show', () => {
  const rust = readFileSync(new URL('../../src-tauri/src/content_type.rs', import.meta.url), 'utf8');
  const all = rust.match(/pub const ALL[^=]*= &\[(.*?)\];/s)[1];
  const consts = Object.fromEntries([...rust.matchAll(/pub const (\w+): &str = "([^"]+)";/g)].map((m) => [m[1], m[2]]));
  const labels = [...all.matchAll(/\((\w+), "([^"]+)"\)/g)].map((m) => [consts[m[1]], m[2]]);
  assert.deepEqual(CONTENT_TYPES, labels);
  assert.equal(NOTE_TYPE, consts.NOTE);
  assert.ok(isMarkupType(NOTE_TYPE));
  assert.ok(!isMarkupType('text/plain'));
});

test('a bound control is read as the text the backend stores', () => {
  assert.equal(boundValue({ type: 'checkbox', checked: true, value: 'on' }), 'true');
  assert.equal(boundValue({ type: 'checkbox', checked: false, value: 'on' }), 'false');
  assert.equal(boundValue({ type: 'range', value: '7' }), '7');
  assert.equal(boundValue({ type: 'time', value: '09:15' }), 'T09:15');
  assert.equal(boundValue({ type: 'time', value: '' }), '');
  assert.equal(boundValue({ type: 'datetime-local', value: '2026-11-09T14:30' }), '2026-11-09T14:30');
  assert.equal(boundValue({ type: 'select-one', value: 'done' }), 'done');
  assert.deepEqual(bindingOf({ bind: 'fields.dose', note: 'abc' }), { prop: 'fields.dose', noteId: 'abc' });
  assert.equal(bindingOf({ bind: 'title' }), null);
  assert.equal(bindingOf({}), null);
});

test('a sidebar entry is the title, or something to click when there is none', () => {
  assert.equal(noteLabel({ id: 'abcdef123456', title: 'Dune' }), 'Dune');
  assert.equal(noteLabel({ id: 'abcdef123456', title: '  Dune  ' }), 'Dune');
  assert.equal(noteLabel({ id: 'abcdef123456', title: '' }), 'Untitled (abcdef12)');
  assert.equal(noteLabel({ id: 'abcdef123456', title: '   ' }), 'Untitled (abcdef12)');
});

test('prettify applies as the smallest single change', () => {
  assert.equal(minimalChange('same', 'same'), null);
  const apply = (a, c) => a.slice(0, c.from) + c.insert + a.slice(c.to);
  const cases = [
    ['(map (lambda (x) x) xs)', '(map (λ (x) x) xs)'],
    ['(map (λ (x) x) xs)', '(map (lambda (x) x) xs)'],
    ['a lambda b lambda c', 'a λ b λ c'],
    ['', 'x'],
    ['x', ''],
    ['aaa', 'aa'],
  ];
  for (const [a, b] of cases) assert.equal(apply(a, minimalChange(a, b)), b, `${a} -> ${b}`);
  // one change: from the first difference to the last
  assert.deepEqual(minimalChange('(lambda (x) x)', '(λ (x) x)'), { from: 1, to: 7, insert: 'λ' });
});

test('a task box says which note and where; a box with no note cannot be ticked', () => {
  assert.deepEqual(taskOf({ taskAt: '12', taskNote: 'n1' }), { noteId: 'n1', at: 12 });
  assert.equal(taskOf({ taskAt: '12' }), null, 'no note to change');
  assert.equal(taskOf({ taskNote: 'n1' }), null, 'no place in it');
  assert.equal(taskOf({ taskAt: 'x', taskNote: 'n1' }), null);
  assert.equal(taskOf({ taskAt: '-1', taskNote: 'n1' }), null);
  assert.equal(taskOf({ bind: 'dose', note: 'n1' }), null, 'a bound input is not a task box');
  assert.equal(taskOf(undefined), null);
});

test('math elements are set by KaTeX: a div as a display equation, a span inline', () => {
  const el = (tagName, math) => ({ tagName, dataset: { math }, classList: { add() {} } });
  const [inline, display] = [el('SPAN', 'x^2'), el('DIV', 'y')];
  const root = { querySelectorAll: (sel) => (sel === '.math[data-math]' ? [inline, display] : []) };
  const calls = [];
  renderMath(root, (tex, element, options) => calls.push([tex, element, options]));
  assert.equal(calls.length, 2);
  assert.deepEqual(calls[0].slice(0, 2), ['x^2', inline]);
  assert.equal(calls[0][2].displayMode, false);
  assert.equal(calls[1][2].displayMode, true);
  assert.equal(calls[0][2].trust, false, 'nothing that follows links or loads files');
  assert.equal(MATH_OPTIONS.throwOnError, true);
});

test('bad TeX leaves the TeX showing, marked, with the reason', () => {
  const classes = [];
  const bad = { tagName: 'SPAN', dataset: { math: '\\frac{' }, classList: { add: (c) => classes.push(c) }, title: '' };
  const root = { querySelectorAll: () => [bad] };
  renderMath(root, () => {
    throw new Error('KaTeX parse error: unexpected end');
  });
  assert.deepEqual(classes, ['math-error']);
  assert.match(bad.title, /parse error/);
});

test('only web and mail addresses are opened from a link', () => {
  for (const ok of ['https://example.org/a?b=c', 'http://x.org', 'HTTPS://X.ORG', 'mailto:a@b.c', '  https://x.org  ']) {
    assert.equal(externalUrl(ok), ok.trim(), ok);
  }
  for (const bad of ['javascript:alert(1)', 'data:text/html,x', 'file:///etc/passwd', 'tel:123', 'other.md', '#frag', '/path', '', 'ftp://x', 'https', null, undefined, 5]) {
    assert.equal(externalUrl(bad), null, String(bad));
  }
});

test('the toolbar has each inline format once, and the tag formats wrap and unwrap like the marks', () => {
  assert.equal(new Set(INLINE_FORMATS.map((f) => f.id)).size, INLINE_FORMATS.length);
  assert.ok(INLINE_FORMATS.every((f) => f.icon.startsWith('ph-') && f.title));
  // the tags that the marks already write are not repeated
  assert.ok(!INLINE_FORMATS.some((f) => ['<strong>', '<em>', '<del>'].includes(f.open)));
  for (const id of ['small', 'mark', 'sub', 'sup', 'ins']) {
    const f = fmt(id);
    const wrapped = apply('a word here', toggleInline('a word here', 2, 6, f));
    assert.equal(wrapped, `a ${f.open}word${f.close} here`, id);
    assert.equal(apply(wrapped, toggleInline(wrapped, 2 + f.open.length, 6 + f.open.length, f)), 'a word here', id);
  }
  assert.equal(formatTitle(fmt('bold')), 'Bold (**…**, Cmd+B)');
  assert.equal(formatTitle(fmt('mark')), 'Highlight (<mark>…</mark>)');
});
