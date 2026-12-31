import test from 'node:test';
import assert from 'node:assert/strict';
import { createNoteHistory } from '../note-history.js';

const at = (id, top = 0) => ({ id, top });

test('back and forward go over the notes visited, with where each was read to', () => {
  const h = createNoteHistory();
  assert.equal(h.next('back', at('a')), null);
  h.visit(at('a', 40), at('b'));
  h.visit(at('b'), at('c'));
  const b = h.next('back', at('c'));
  assert.equal(b.id, 'b');
  h.travel('back', b, at('c', 7));
  const a = h.next('back', at('b'));
  assert.deepEqual(a, at('a', 40));
  h.travel('back', a, at('b'));
  assert.equal(h.next('back', at('a')), null);
  const again = h.next('forward', at('a'));
  assert.equal(again.id, 'b');
  h.travel('forward', again, at('a'));
  assert.deepEqual(h.next('forward', at('b')), at('c', 7));
});

test('opening a note after going back lets go of what was ahead', () => {
  const h = createNoteHistory();
  h.visit(at('a'), at('b'));
  h.travel('back', h.next('back', at('b')), at('b'));
  h.visit(at('a'), at('c'));
  assert.equal(h.next('forward', at('c')), null);
  assert.equal(h.next('back', at('c')).id, 'a');
});

test('a new note not saved is no place, and backing out of it leaves nothing behind twice', () => {
  const h = createNoteHistory();
  h.visit(at('a'), null);
  assert.equal(h.next('back', null).id, 'a');
  h.visit(null, at('a'));
  assert.equal(h.next('back', at('a')), null);
});

test('a deleted note is not gone back to, nor is the note on show', () => {
  const h = createNoteHistory();
  h.visit(at('a'), at('b'));
  h.visit(at('b'), at('a'));
  h.forget('b');
  assert.equal(h.next('back', at('a')), null);
  assert.equal(h.next('back', null).id, 'a');
});

test('a day of the journal with no note is a place, by its day', () => {
  const h = createNoteHistory();
  h.visit({ day: '2026-12-29', top: 0 }, at('a'));
  assert.equal(h.next('back', at('a')).day, '2026-12-29');
});
