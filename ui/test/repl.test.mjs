import { test } from 'node:test';
import assert from 'node:assert/strict';
import { atEdge, stepHistory } from '../repl-composer.js';

test('the history pointer stays between the oldest input and the line being typed', () => {
  assert.equal(stepHistory(3, 3, -1), 2);
  assert.equal(stepHistory(3, 0, -1), 0);
  assert.equal(stepHistory(3, 2, 1), 3);
  assert.equal(stepHistory(3, 3, 1), 3);
  assert.equal(stepHistory(0, 0, -1), 0);
});

test('an arrow key goes through the history only from the first or last line, with no selection', () => {
  assert.equal(atEdge('(+ 1 2)', 3, 3, -1), true);
  assert.equal(atEdge('(+ 1 2)', 3, 3, 1), true);
  assert.equal(atEdge('a\nb', 2, 2, -1), false, 'on the second line, Up moves the caret');
  assert.equal(atEdge('a\nb', 1, 1, 1), false, 'on the first line of two, Down moves the caret');
  assert.equal(atEdge('a\nb', 3, 3, 1), true);
  assert.equal(atEdge('abc', 0, 2, -1), false, 'a selection is left alone');
});
