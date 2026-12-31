// Where a sentence of the model's goes, and what it does to the text around it (ui/write-on.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { EditorState } from '@codemirror/state';
import { insertion, placeOf, typedNext } from '../write-on.js';

const state = (doc, anchor, head = anchor) => EditorState.create({ doc, selection: { anchor, head } });

test('it goes at the cursor, or at the end of the word the cursor is in', () => {
  assert.equal(placeOf(state('one two', 1)), 3);
  assert.equal(placeOf(state('one two', 3)), 3);
  assert.equal(placeOf(state('one two', 4)), 4);
  assert.equal(placeOf(state('one\ntwo', 2)), 3);
  assert.equal(placeOf(state('one two', 6), true), 7);
  assert.equal(placeOf(state('one two', 4), true), 7);
});

test('it goes after a selection, whichever way it was made', () => {
  assert.equal(placeOf(state('one two', 0, 2)), 2);
  assert.equal(placeOf(state('one two', 2, 0)), 2);
});

test('it does not run into what follows', () => {
  const put = (doc, at, text) => state(doc, at).update(insertion(state(doc, at), at, text)).state.doc.toString();
  assert.equal(put('a. b', 3, 'New.'), 'a. New. b');
  assert.equal(put('a. b', 2, ' New.'), 'a. New. b');
  assert.equal(put('a.\nb', 2, ' New.'), 'a. New.\nb');
});

test('what has come is typed in about half a second, however much it is', () => {
  for (const n of [1, 30, 200, 2000]) {
    let [left, frames] = [n, 0];
    while (left > 0) { left -= typedNext(left); frames++; }
    assert.equal(left, 0);
    assert.ok(frames * 16 < 1100, `${n}: ${frames}`);
  }
});
