import { test } from 'node:test';
import assert from 'node:assert/strict';
import { blockEnd } from '../chat-stream.js';

test('a block is finished at the blank line after it, not before', () => {
  assert.equal(blockEnd('One paragraph so far'), -1);
  assert.equal(blockEnd('One paragraph\n'), -1);
  const t = 'One paragraph\n\nTwo is on its way';
  assert.equal(t.slice(0, blockEnd(t)), 'One paragraph\n\n');
});

test('the last finished block is the one that ends the text drawn', () => {
  const t = 'A\n\nB\n\nC in progress';
  assert.equal(t.slice(0, blockEnd(t)), 'A\n\nB\n\n');
  assert.equal(t.slice(3, blockEnd(t, 3)), 'B\n\n');
});

test('a blank line inside a code fence does not end a block, and one after it does', () => {
  const open = 'Intro\n\n```js\nlet a;\n\nlet b;';
  assert.equal(open.slice(0, blockEnd(open)), 'Intro\n\n');
  const shut = open + '\n```\n\nAfter';
  assert.equal(shut.slice(0, blockEnd(shut)), open + '\n```\n\n');
});

test('leading blank lines are not a block', () => {
  assert.equal(blockEnd('\n\n\nText'), -1);
});
