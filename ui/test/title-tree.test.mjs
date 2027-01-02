import { test } from 'node:test';
import assert from 'node:assert/strict';
import { keptDelimiter, projectTitles, TITLE_DELIMITERS } from '../title-tree.js';

const note = (id, title, modified, extra = {}) => ({ id, title, label: title, modified, created: modified, ...extra });
const children = [
  note('ui', 'Projects/Coqui/UI Complaints', '2026-12-01'),
  note('mem', 'Projects/Coqui/Memory Issues', '2026-12-03'),
  note('goals', 'Projects/Coqui/Marketing Goals', '2026-12-02'),
];
const tree = (notes = children, opts = {}) => projectTitles(notes, { delimiter: '/', ...opts });

test('filter membership and delimiter presentation are independent and never mutate summaries', () => {
  const before = structuredClone(children);
  assert.equal(projectTitles(children).roots.length, 3);
  assert.equal(projectTitles(children, { query: 'complaints' }).roots.length, 1);
  assert.equal(tree().roots.length, 1);
  assert.equal(tree(children, { query: 'complaints' }).nodes.size, 3);
  assert.deepEqual(children, before);
});

test('real ancestors resolve before filtering; implicit parents contain only matching children', () => {
  const parent = note('p', 'Projects/Coqui', '2026-11-01');
  const { nodes } = tree([...children, parent], { query: 'complaints' });
  assert.equal(nodes.get('title:Projects').note, null);
  assert.equal(nodes.get('title:Projects/Coqui').note.id, 'p');
  assert.deepEqual(nodes.get('title:Projects/Coqui').children.map((n) => n.note.id), ['ui']);
});

test('implicit parents use the newest matching descendant while real nodes use their own timestamp', () => {
  const other = note('other', 'Other', '2026-12-02');
  assert.equal(tree([...children, other]).roots[0].title, 'Projects');
  assert.equal(tree([...children, other], { desc: false }).roots[0].title, 'Other');
  assert.deepEqual(tree().nodes.get('title:Projects/Coqui').children.map((n) => n.note.id), ['mem', 'goals', 'ui']);
  assert.equal(tree(children, { query: 'complaints' }).roots[0].modified, '2026-12-01');
  const parent = note('p', 'Projects', '2026-01-01');
  assert.equal(tree([...children, parent, other]).roots[0].title, 'Other');
});

test('complete exact prefixes distinguish identically labelled branches and case', () => {
  const { nodes } = tree([...children, note('personal', 'Personal/Coqui/UI Complaints', '2026-12-01'), note('lower', 'projects/Coqui/UI Complaints', '2026-12-01')]);
  assert.equal(nodes.get('title:Personal/Coqui/UI Complaints').note.id, 'personal');
  assert.equal(nodes.get('title:projects/Coqui/UI Complaints').note.id, 'lower');
  assert.equal(nodes.get('title:Projects/Coqui/UI Complaints').note.id, 'ui');
});

test('all delimiters are literal; empty segments preserve exact identities and untitled notes survive', () => {
  for (const delimiter of TITLE_DELIMITERS.filter(Boolean)) {
    const title = `${delimiter}A${delimiter}${delimiter}B${delimiter}`;
    const { nodes } = projectTitles([note('x', title, '1')], { delimiter });
    assert.equal([...nodes.values()].find((n) => n.note)?.note.title, title);
    assert.equal(nodes.size, 5);
  }
  assert.equal(tree([note('empty', '', '1', { label: 'Untitled' })]).roots[0].note.id, 'empty');
});

test('locked titles are atomic and never contribute title-prefix groups', () => {
  const { roots, nodes } = tree([note('secret', 'Secret/Private/Title', '1', { locked: true })]);
  assert.equal(roots.length, 1);
  assert.equal(nodes.size, 1);
  assert.equal(roots[0].children.length, 0);
  assert.equal(roots[0].note.id, 'secret');
});

test('equal timestamps sort deterministically regardless of input order', () => {
  const notes = [note('z', 'A/Z', '1'), note('a', 'A/A', '1')];
  const ids = (ns) => tree(ns).roots[0].children.map((n) => n.note.id);
  assert.deepEqual(ids(notes), ['a', 'z']);
  assert.deepEqual(ids([...notes].reverse()), ids(notes));
});

test('a real parent is not shadowed by an implicit one when the delimiter is spaced', () => {
  const notes = [
    note('src', 'Coqui source', '2026-11-01'),
    note('a', 'Coqui source - a', '2026-12-01'),
    note('b', 'Coqui source - b', '2026-12-02'),
    note('c', 'Coqui source - c', '2026-12-03'),
  ];
  const { roots, nodes } = projectTitles(notes, { delimiter: '-' });
  assert.deepEqual([...nodes.values()].filter((n) => !n.note).map((n) => n.title), [], 'no virtual note: Coqui source exists');
  assert.equal(roots.length, 1);
  assert.equal(roots[0].note.id, 'src');
  assert.deepEqual(roots[0].children.map((n) => n.note.id), ['c', 'b', 'a']);
});

test('a spaced title is the folder its spaced children sit in, not a sibling of it', () => {
  const notes = [note('ranks', 'Earth 2736 / Nazghul / Ranks', '2026-12-02'), note('naz', 'Earth 2736 / Nazghul', '2026-12-01')];
  for (const order of [notes, [...notes].reverse()]) {
    const { roots, nodes } = tree(order);
    assert.equal(roots.length, 1);
    const earth = roots[0];
    assert.equal(earth.note, null, 'Earth 2736 is a group: no note has that title');
    assert.deepEqual(earth.children.map((n) => n.note?.id), ['naz'], 'one Nazghul, and it is the note');
    const naz = nodes.get('title:Earth 2736/Nazghul');
    assert.equal(naz.title, 'Earth 2736 / Nazghul', 'a real node keeps its exact title');
    assert.deepEqual(naz.children.map((n) => n.note.id), ['ranks']);
  }
});

test('two titles that differ only in spacing are both shown, the exact path first', () => {
  const { roots } = tree([note('spaced', 'A / B', '2'), note('exact', 'A/B', '1'), note('kid', 'A/B/C', '3')]);
  const ids = roots[0].children.map((n) => n.note.id).sort();
  assert.deepEqual(ids, ['exact', 'spaced']);
  assert.deepEqual(roots[0].children.find((n) => n.note.id === 'exact').children.map((n) => n.note.id), ['kid']);
});

test('titles are split at / unless another mark, or the flat list, was picked', () => {
  assert.equal(keptDelimiter(), '/');
  assert.equal(keptDelimiter({ notesDelimiter: '' }), '/', 'flat from when it was the default');
  assert.equal(keptDelimiter({ notesDelimiter: '', notesFlat: true }), '');
  assert.equal(keptDelimiter({ notesDelimiter: '-' }), '-');
  assert.equal(keptDelimiter({ notesDelimiter: '#' }), '/');
});
