import test from 'node:test';
import assert from 'node:assert/strict';
import { mergeNotes, sameNote } from '../note-merge.js';

const f = (name, text) => ({ name, text });
const base = { title: 'T', content: 'one', content_type: 'x', tags: ['a', 'b'], fields: [f('k', '1'), f('l', '2')] };

test('a note as read is the same note, however it is put', () => {
  assert.ok(sameNote(base, { ...base, title: ' T ', tags: ['b', 'a', 'a'], fields: [f('l', '2'), f(' k', '1'), f('', '')] }));
  assert.ok(sameNote({ ...base, content: 'a\r\nb' }, { ...base, content: 'a\nb' }));
  assert.ok(!sameNote(base, { ...base, content: 'one ' }));
  assert.ok(!sameNote(base, { ...base, fields: [f('k', '1')] }));
});

test('changes to different parts are put together', () => {
  const mine = { ...base, content: 'mine', tags: ['a', 'b', 'm'], fields: [f('k', 'mine'), f('l', '2')] };
  const theirs = { ...base, title: 'U', tags: ['a', 't'], fields: [f('k', '1'), f('n', 'new')] };
  const { note, conflicts } = mergeNotes(base, mine, theirs);
  assert.deepEqual(conflicts, []);
  assert.ok(sameNote(note, { title: 'U', content: 'mine', content_type: 'x', tags: ['a', 'm', 't'], fields: [f('k', 'mine'), f('n', 'new')] }));
});

test('the same change on both sides is no conflict; two different ones are, and mine is kept', () => {
  assert.deepEqual(mergeNotes(base, { ...base, content: 'x' }, { ...base, content: 'x' }).conflicts, []);
  const { note, conflicts } = mergeNotes(base, { ...base, content: 'mine', fields: [f('l', '2')] }, { ...base, content: 'theirs', fields: [f('k', '9'), f('l', '2')] });
  assert.deepEqual(conflicts, ['content', 'field k']);
  assert.equal(note.content, 'mine');
  assert.deepEqual(note.fields, [f('l', '2')]);
});
