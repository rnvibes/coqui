// Writing a Rana note: lists that go on, table rows' cells, Scheme mode in an `@(`, and the parentheses' depths (ui/wysiwyg.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { EditorState } from '@codemirror/state';
import { ensureSyntaxTree } from '@codemirror/language';
import { coquiMarkup } from '../lang/language.js';
import { listPrefix, nextPrefix, parenDepths, rowAt, schemeOpenAt } from '../wysiwyg.js';

/** A note's text, parsed, with the cursor where `|` is. */
function at(src) {
  const head = src.indexOf('|');
  const doc = src.replace('|', '');
  const state = EditorState.create({ doc, selection: { anchor: head }, extensions: [coquiMarkup] });
  ensureSyntaxTree(state, doc.length, 5000);
  return { state, head };
}

test('an item goes on with the same marks, bare until text follows, and a box empty', () => {
  assert.equal(nextPrefix(listPrefix('* a')), '*');
  assert.equal(nextPrefix(listPrefix('+* b')), '+*');
  assert.equal(nextPrefix(listPrefix('  * indented')), '  *');
  // an item split in two: the text after the cursor needs the space to stay an item
  assert.equal(nextPrefix(listPrefix('* a'), true), '* ');
  // a task has its space and an empty box, ticked or not
  assert.equal(nextPrefix(listPrefix('+ [x] done')), '+ [ ] ');
  assert.equal(nextPrefix(listPrefix('*+ [ ] todo')), '*+ [ ] ');
  assert.equal(listPrefix('* [ ]').length, 5);
  // a mark needs its space, and a box its space or the end
  assert.equal(listPrefix('*bold*'), null);
  assert.equal(listPrefix('2 * 3'), null);
  assert.equal(listPrefix('* [x]y').box, null);
});

test('the cells of a row are between the bars the grammar reads, not a | in code, a script or an escape', () => {
  const cells = (doc, n = 1) => {
    const state = EditorState.create({ doc, extensions: [coquiMarkup] });
    ensureSyntaxTree(state, doc.length, 5000);
    const row = rowAt(state, state.doc.line(n));
    return row && row.cells.map((c) => state.sliceDoc(c.from, c.to).trim());
  };
  assert.deepEqual(cells('| a | b |'), ['a', 'b']);
  assert.deepEqual(cells('  | a | b'), ['a', 'b']);
  assert.deepEqual(cells('| `a|b` | c |'), ['`a|b`', 'c']);
  assert.deepEqual(cells('| a \\| b | c |'), ['a \\| b', 'c']);
  assert.deepEqual(cells('| @(or #t 1) | c |'), ['@(or #t 1)', 'c']);
  assert.deepEqual(cells('|   |   |'), ['', '']);
  assert.equal(cells('a | b |'), null);
  assert.equal(cells('|'), null);
  assert.equal(cells('```\n| a | b |\n```', 2), null);
});

test('parentheses and brackets have their depth; strings, comments and characters hold none', () => {
  const depths = (s) => parenDepths(s).map(([i, d]) => `${s[i]}${d}`).join(' ');
  assert.equal(depths('(a (b [c]) d)'), '(0 (1 [2 ]2 )1 )0');
  assert.equal(depths('(f ")(" ; )\n #\\( x)'), '(0 )0');
  assert.equal(depths('(a #| ( |# b)'), '(0 )0');
  assert.equal(depths('a))'), ')-1 )-1');
});

test('Scheme mode is inside an @( that is still open at the cursor', () => {
  const open = (src) => {
    const { state, head } = at(src);
    return schemeOpenAt(state, head);
  };
  assert.equal(open('Text @(+ 1 |'), 6);
  assert.equal(open('Text @(+ 1 (* 2 |'), 6);
  assert.equal(open('Text @(+ 1 2)|'), null);
  assert.equal(open('Text @(+ 1| 2)'), 6); // inside one that is closed after the cursor
  assert.equal(open('Text @|(+ 1'), null);
  // over lines, but not past a blank line
  assert.equal(open('Text @(list 1\n2 |'), 6);
  assert.equal(open('Text @(list 1\n\nMore |'), null);
  // code and escapes are not expressions
  assert.equal(open('`@(x |`'), null);
  assert.equal(open('\\@(x |'), null);
  // a string's parenthesis closes nothing
  assert.equal(open('@(f ")" |'), 1);
});
