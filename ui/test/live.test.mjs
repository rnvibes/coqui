// Live mode: which marks are hidden, and where the cursor makes them text again (ui/live.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { EditorState, Text } from '@codemirror/state';
import { ensureSyntaxTree } from '@codemirror/language';
import { coquiMarkup } from '../lang/language.js';
import { blocksIn, gapsIn, liveMarks, listItems, mathIn, openAt, partsField, partsIn, rawBlocks, seamsIn, setParts, tablesIn, toggleTask, writingScheme } from '../live.js';

/** A note's text, parsed, with the cursor at `head` (by default at the end, on a line of its own). */
function stateOf(src, head = null) {
  const doc = head === null ? `${src}\n\nend` : src;
  const state = EditorState.create({ doc, selection: { anchor: head ?? doc.length }, extensions: [coquiMarkup] });
  ensureSyntaxTree(state, doc.length, 5000);
  return state;
}

/** The text as it is read: what is hidden taken out, an item's marks as what is drawn for them. */
function shown(src, head = null) {
  const state = stateOf(src, head);
  let text = state.doc.toString();
  const drawn = liveMarks(state).filter((m) => m.type === 'hide' || m.type === 'item').sort((a, b) => b.from - a.from);
  for (const m of drawn) {
    const mark = m.type === 'hide' ? '' : `${m.ordinal === null ? (m.done === null ? '•' : '') : `${m.ordinal}.`}${m.done === null ? '' : m.done ? '☑' : '☐'} `;
    text = text.slice(0, m.from) + mark + text.slice(m.to);
  }
  return head === null ? text.slice(0, -5) : text;
}

test('marks are hidden away from the cursor', () => {
  assert.equal(shown('## Title'), 'Title');
  assert.equal(shown('a **b** _c_ __d__ ~e~ `f` g'), 'a b c d e f g');
  assert.equal(shown('**bold _and italic_ too**'), 'bold and italic too');
  assert.equal(shown('_**both**_'), 'both');
  assert.equal(shown('> quoted\n> > twice'), 'quoted\ntwice');
  assert.equal(shown('not \\*a mark'), 'not *a mark');
  assert.equal(shown('[[Title]] and [[a label|Title]]'), 'Title and a label');
});

test('marks the cursor touches are text, and only those', () => {
  const src = '# T\n\na **b** _c_';
  assert.equal(shown(src, 0), '# T\n\na b c');
  assert.equal(shown(src, src.indexOf('b*')), 'T\n\na **b** c');
  assert.equal(shown(src, src.indexOf('** _') + 2), 'T\n\na **b** c');
  assert.equal(shown(src, src.length), 'T\n\na b _c_');
  // inside a nested format, the one around it is touched too
  assert.equal(shown('**a _b_ c**', 5), '**a _b_ c**');
  assert.equal(shown('**a _b_ c**', 2), '**a b c**');
  // an item's marks, not its text
  assert.equal(shown('* one', 5), '• one');
  assert.equal(shown('* one', 2), '* one');
});

test('a selection makes text of all it covers', () => {
  const doc = '**a** and **b** and **c**';
  const state = EditorState.create({ doc, selection: { anchor: 3, head: 12 }, extensions: [coquiMarkup] });
  ensureSyntaxTree(state, doc.length, 5000);
  assert.deepEqual(liveMarks(state).filter((m) => m.type === 'hide').map((m) => m.from), [20, 23]);
});

test('items are drawn with their bullet, their number as the page counts it, or their box', () => {
  assert.equal(shown('* a\n* b'), '• a\n• b');
  assert.equal(shown('+ a\n++ x\n++ y\n+ b\n++ z'), '1. a\n1. x\n2. y\n2. b\n1. z');
  assert.equal(shown('+ a\n+* x\n+ b'), '1. a\n• x\n2. b');
  assert.equal(shown('+ a\n\n+ b'), '1. a\n\n1. b');
  assert.equal(shown('+ a\ngoes on\n+ b'), '1. a\ngoes on\n2. b');
  assert.equal(shown('+ a\n# H\n+ b'), '1. a\nH\n1. b');
  assert.equal(shown('* [ ] todo\n* [x] done\n+ [ ] first'), '☐ todo\n☑ done\n1.☐ first');
  // no deeper than one level more than the item before it
  assert.equal(listItems(Text.of(['* a', '**** b']), 2).get(2).depth, 2);
});

test('the bare marks Enter leaves are set in as the item they begin', () => {
  const depth = (src, head = src.length) => {
    const at = src.lastIndexOf('\n') + 1;
    return liveMarks(stateOf(src, head)).find((m) => m.type === 'line' && m.class === 'cm-live-item' && m.from === at)?.depth;
  };
  assert.equal(depth('* a\n*'), 1);
  assert.equal(depth('* a\n** b\n*** c\n***'), 3);
  assert.equal(depth('+ a\n++ b\n++'), 2);
  // the space after them changes nothing
  assert.equal(depth('* a\n** b\n*** c\n*** '), 3);
  // no deeper than under the item above
  assert.equal(depth('* a\n***'), 2);
  // text to the parser: with no item above, or in a fence, or with the cursor elsewhere
  assert.equal(depth('a\n***'), undefined);
  assert.equal(depth('* a\n\n***'), undefined);
  assert.equal(depth('* a\n```\n**'), undefined);
  assert.equal(depth('* a\n**', 1), undefined);
});

test('what is not markup keeps its marks: fences, math, code, tags, scripts and table rows', () => {
  for (const src of [
    '```\n# x\n* **a** _b_\n```', '````\n```\n**x**\n````', '> ```\n> **x**\n> ```'.replace(/> /g, ''),
    '$$\n* a _b_\n$$', '$$ \\{ a \\} $$', 'an $\\{a\\} + _b_$ here',
    '| **a** | [[b]] |\n|-------|-------|', '<code>\n**a**\n</code>', '<script>\n(define x "**a**")\n</script>', '@(f "**a**")', '{{Note::field}}', '<b>x</b>',
  ]) assert.equal(shown(src), src);
  assert.equal(shown('`**a**`'), '**a**');
  assert.equal(shown('```\n**a**\n```\n**b**'), '```\n**a**\n```\nb');
  // money is not math
  assert.equal(shown('$5 and **b** for $6'), '$5 and b for $6');
});

test('a fence runs to its closer, or to the end; $$ only to its closer', () => {
  const blocks = (s) => rawBlocks(Text.of(s.split('\n'))).map((r) => s.slice(r.from, r.to));
  assert.deepEqual(blocks('a\n```js\nb\n```\nc'), ['```js\nb\n```']);
  assert.deepEqual(blocks('```\nb\nc'), ['```\nb\nc']);
  assert.deepEqual(blocks('a ```b``` c'), []);
  assert.deepEqual(blocks('$$ x $$\ny'), ['$$ x $$']);
  assert.deepEqual(blocks('$$\nx\n$$\ny'), ['$$\nx\n$$']);
  assert.deepEqual(blocks('$$ and\nno more'), []);
});

test('ticking a box changes its one character', () => {
  const tick = (doc, pos) => {
    const state = EditorState.create({ doc });
    const change = toggleTask(state, pos);
    return change && state.update(change).state.doc.toString();
  };
  assert.equal(tick('* [ ] a [ ] b', 0), '* [x] a [ ] b');
  assert.equal(tick('* a\n+* [X] b', 4), '* a\n+* [ ] b');
  assert.equal(tick('* a', 0), null);
});

test('only what is asked for is read', () => {
  const src = Array.from({ length: 50 }, (_, i) => `**${i}**`).join('\n\n');
  const state = stateOf(src);
  const line = state.doc.line(21);
  const found = liveMarks(state, line.from, line.to);
  assert.deepEqual(found.filter((m) => m.type === 'hide').map((m) => m.from), [line.from, line.to - 2]);
});

test('the parts are the expressions, the inclusions and the images the parser would run', () => {
  const parts = (src) => partsIn(stateOf(src)).filter((p) => p.kind === 'script').map((p) => p.text);
  assert.deepEqual(parts('a @(+ 1 2) and {{Note::field}}\n\n<image note="X" width="50%"/>'), ['@(+ 1 2)', '{{Note::field}}', '<image note="X" width="50%"/>']);
  assert.deepEqual(parts('**bold @(f) _and {{N}}_**'), ['@(f)', '{{N}}']);
  assert.deepEqual(parts('# @(title)\n* {{N}}\n<well>\n@(f\n  1)\n</well>'), ['@(title)', '{{N}}', '@(f\n  1)']);
  for (const src of ['`@(f)`', '\\@(f)', '```\n@(f)\n```', '$$\n{{N}}\n$$', '| @(f) | {{N}} |', '<script>\n(f "@(g)")\n</script>', '<!-- @(f) -->', '<b>x</b>', '@(f']) assert.deepEqual(parts(src), [], src);
});

test('Scheme is being written in an @( or a script, and not beside one', () => {
  const at = (src) => writingScheme(stateOf(src.replace('¦', ''), src.indexOf('¦')));
  assert.equal(at('a @(+ 1¦ 2) b'), true);
  assert.equal(at('a @(+ 1¦'), true);
  assert.equal(at('<script>\n(define¦ x 1)\n</script>'), true);
  assert.equal(at('a @(+ 1 2) b¦'), false);
  assert.equal(at('{{No¦te}}'), false);
});

/** What is drawn of the parts told of, as the text each takes the place of. */
function drawnParts() {
  const field = partsField();
  const start = (doc, anchor, given) => {
    const state = EditorState.create({ doc, selection: { anchor }, extensions: [coquiMarkup, field] });
    return state.update({ effects: setParts.of(given.map(([text, html, block = false]) => ({ from: doc.indexOf(text), to: doc.indexOf(text) + text.length, text, html, block }))) }).state;
  };
  const drawn = (state) => {
    const out = [];
    state.field(field).deco.between(0, state.doc.length, (from, to, d) => void out.push([state.sliceDoc(from, to), Boolean(d.spec.block)]));
    return out;
  };
  return { start, drawn };
}

test('a part is drawn away from the cursor, when it shows something', () => {
  const { start, drawn } = drawnParts();
  const doc = 'x @(a) y @(define b 1)\n\n  {{N}} \n\nz {{N}} w';
  const told = [['@(a)', '3'], ['@(define b 1)', ''], ['{{N}}', '<p>n</p>', true]];
  assert.deepEqual(drawn(start(doc, 0, told)), [['@(a)', false], ['  {{N}} ', true]]);
  // touched at its edge, it is text
  assert.deepEqual(drawn(start(doc, 2, told)), [['  {{N}} ', true]]);
  // a block in a line with other text is in the line
  assert.deepEqual(drawn(start('z {{N}} w', 0, [['{{N}}', '<p>n</p>', true]])), [['{{N}}', false]]);
});

test('a part goes along with the text, and is dropped when its own changes', () => {
  const { start, drawn } = drawnParts();
  const state = start('x @(a) y', 0, [['@(a)', '3']]);
  assert.deepEqual(drawn(state.update({ changes: { from: 0, insert: 'more ' } }).state), [['@(a)', false]]);
  assert.deepEqual(drawn(state.update({ changes: { from: 4, insert: 'b' } }).state), []);
  assert.deepEqual(drawn(state.update({ changes: { from: 1, to: 7 } }).state), []);
});

test('a part does not open under a pressed pointer', () => {
  const { start, drawn } = drawnParts();
  const state = start('x @(a) y', 0, [['@(a)', '3']]);
  assert.deepEqual(drawn(state.update({ selection: { anchor: 3 }, userEvent: 'select.pointer' }).state), [['@(a)', false]]);
  assert.deepEqual(drawn(state.update({ selection: { anchor: 3 }, userEvent: 'select' }).state), []);
});

test('math in a line is where the parser reads it', () => {
  const found = (t) => mathIn(t).map(([a, b]) => t.slice(a, b));
  assert.deepEqual(found('a $x^2$ and $\\frac{a}{b}$, $$y$$'), ['$x^2$', '$\\frac{a}{b}$', '$$y$$']);
  for (const t of ['costs $5 and $6', '$ a $', '\\$x$', '`$x$`', '$x', '$$ $$', '$a$1']) assert.deepEqual(found(t), [], t);
  assert.deepEqual(found('$a\\$b$'), ['$a\\$b$']);
});

test('a table starts at a bar, or over a separator, and ends where the bars do', () => {
  const found = (t) => tablesIn(Text.of(t.split('\n'))).map((r) => t.slice(r.from, r.to));
  assert.deepEqual(found('x\n| a |\n|---|\n| 1 |\ny'), ['| a |\n|---|\n| 1 |']);
  assert.deepEqual(found('a | b\n--- | :-:\n1 | 2\n\nz'), ['a | b\n--- | :-:\n1 | 2']);
  assert.deepEqual(found('a | b\nc | d'), []);
  assert.deepEqual(found('[[a|b]]\n[[a|b]]'), []);
  assert.deepEqual(found('# a | b\n---|---'), []);
});

test('the blocks are found with their kind, and the outermost tag of several', () => {
  const parts = (src) => partsIn(stateOf(src)).map((p) => [p.kind, p.text]);
  assert.deepEqual(parts('| a |\n|---|\n| @(f) $x$ |'), [['table', '| a |\n|---|\n| @(f) $x$ |']]);
  assert.deepEqual(parts('```js\n$x$ <b>y</b>\n```'), [['code', '```js\n$x$ <b>y</b>\n```']]);
  assert.deepEqual(parts('$$\nx_a_b\n$$\n\nin **a $y$**'), [['math', '$$\nx_a_b\n$$'], ['math', '$y$']]);
  assert.deepEqual(parts('a\n---\nb'), [['rule', '---']]);
  assert.deepEqual(parts('<code>\n| a |\n@(f)\n</code>'), [['code', '<code>\n| a |\n@(f)\n</code>']]);
  assert.deepEqual(parts('<script>\n(f "```" "$x$")\n</script>'), [['tag', '<script>\n(f "```" "$x$")\n</script>']]);
  const well = '<well>\n<card>one</card> @(f)\n\n<well>two</well>\n</well>';
  assert.deepEqual(parts(well), [['tag', well], ['script', '@(f)']]);
  assert.deepEqual(parts('a <mark>b</mark> c <view note="N"/>'), [['tag', '<mark>b</mark>'], ['tag', '<view note="N"/>']]);
});

test('a mark left open in one block does not hide the next', () => {
  const kinds = (src) => partsIn(stateOf(src)).map((p) => p.kind);
  assert.deepEqual(kinds('a stray ` tick\n\n<code>\nx\n</code>\n\nand ` one'), ['code']);
  assert.deepEqual(kinds('```\n<script>\n```\n\n<well>\na\n</well>'), ['code', 'tag']);
  assert.deepEqual(kinds('| ` | <b |\n\n<well>\na `b` c\n</well>'), ['table', 'tag']);
  assert.deepEqual(kinds('<code>\n```\n</code>\n\n| a |\n\n$x$'), ['code', 'table', 'math']);
});

test('what is not a whole block stays text', () => {
  const parts = (src) => partsIn(stateOf(src)).map((p) => p.text);
  for (const src of ['<well>\nnever closed', 'closed </well>', '* a <b>x\n* y</b>', '> ```\n> a\n> ```', '<!-- <b>x</b> $y$ -->', '$$\nnever closed', '\\<b>x']) assert.deepEqual(parts(src), [], src);
});

test('in a drawn part nothing else is drawn, and in an open one the parts in it are', () => {
  const { start, drawn } = drawnParts();
  const doc = 'top\n<well>\na @(f) b\n</well>\nend';
  const well = '<well>\na @(f) b\n</well>';
  const told = [[well, '<div>a 1 b</div>', true], ['@(f)', '1']];
  assert.deepEqual(drawn(start(doc, 0, told)), [[well, true]]);
  assert.deepEqual(drawn(start(doc, 6, told)), [['@(f)', false]]);
  // a tag that shows nothing is text, with the parts in it drawn
  assert.deepEqual(drawn(start(doc, 0, [[well, ''], ['@(f)', '1']])), [['@(f)', false]]);
});

test('a block is opened in its body, and maths after its dollar', () => {
  const at = (src, kind) => src.slice(openAt(EditorState.create({ doc: src }), { from: 0, to: src.length, text: src, kind }, null));
  assert.equal(at('```js\na\n```', 'code'), 'a\n```');
  assert.equal(at('<well>\na\n</well>', 'tag'), 'a\n</well>');
  assert.equal(at('$x$', 'math'), 'x$');
  assert.equal(at('$$x$$', 'math'), 'x$$');
});

test('blocks are the parser\'s, with or without blank lines between them', () => {
  const kinds = (src) => blocksIn(EditorState.create({ doc: src })).map((b) => `${b.kind} ${b.first}-${b.last}`);
  assert.deepEqual(kinds('# T\n---\n* a\n* b'), ['heading1 1-1', 'rule 2-2', 'list 3-4']);
  assert.deepEqual(kinds('one\ntwo\n* a\nmore\n** b\n*+ c\n+ d'), ['text 1-2', 'list 3-6', 'list 7-7']);
  assert.deepEqual(kinds('> q\n> r\nafter\n: T\n:: D\nmore'), ['quote 1-2', 'text 3-3', 'terms 4-6']);
  assert.deepEqual(kinds('a\n```\nx\n\n# y\n```\nb\n| A |\n|---|\n| 1 |\nc'), ['text 1-1', 'code 2-6', 'text 7-7', 'table 8-10', 'text 11-11']);
  assert.deepEqual(kinds('* a\n\n* b'), ['list 1-1', 'list 3-3']);
});

test('blocks that touch have the page\'s room between them, and those apart have it in the blank line', () => {
  const src = '# T\n---\n* a\n\nend';
  const state = EditorState.create({ doc: src });
  assert.deepEqual(seamsIn(state), [{ from: 4, size: '1.5em' }, { from: 8, size: '1.5em' }]);
  assert.deepEqual(gapsIn(state, 0, src.length), [{ from: 12, size: '0.7em' }]);
  assert.deepEqual(seamsIn(EditorState.create({ doc: '# T\ntext\nmore' })), [{ from: 4, size: '0.32em' }]);
});

test('dots, dashes and arrows are drawn as the character they are read as, away from the cursor', () => {
  const glyphs = (src, head) => liveMarks(stateOf(src, head)).filter((m) => m.type === 'glyph').map((m) => m.text).join('');
  assert.equal(glyphs('next ... a--b x->y y<-x'), '…—→←');
  assert.equal(glyphs('`a...b` \\... @(f "...") $a -> b$'), '');
  assert.equal(glyphs('next ... and -- so', 6), '—');
  assert.deepEqual(partsIn(stateOf('a &darr; `&darr;`')).map((p) => [p.kind, p.text]), [['entity', '&darr;']]);
});
