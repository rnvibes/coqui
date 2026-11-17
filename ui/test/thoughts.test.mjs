import { test } from 'node:test';
import assert from 'node:assert/strict';
import { removeThoughtBlocks } from '../thoughts.js';

test('a thought block goes, with the blank line after it, and the answer stays where it was', () => {
  const chat = '> Why is the sky blue?\n\n<thought>\nLet me think about scattering.\n</thought>\n\nBecause of Rayleigh scattering.\n\n> And red sunsets?\n\n<thought>\nThe light passes through more air.\n</thought>\n\nThe path is longer, so blue is scattered away.';
  const { text, removed } = removeThoughtBlocks(chat);
  assert.equal(removed, 2);
  assert.equal(text, '> Why is the sky blue?\n\nBecause of Rayleigh scattering.\n\n> And red sunsets?\n\nThe path is longer, so blue is scattered away.');
});

test('a note with no thought blocks is as it was, and says none were removed', () => {
  const chat = '> hi\n\nhello';
  assert.deepEqual(removeThoughtBlocks(chat), { text: chat, removed: 0 });
});

test('a thought that ends the note leaves no trailing blanks behind it, and a thought may hold blank lines and markup', () => {
  const { text, removed } = removeThoughtBlocks('> q\n\n<thought>\none\n\n**two**\n</thought>');
  assert.equal(removed, 1);
  assert.equal(text, '> q\n\n');
});
