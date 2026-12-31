import test from 'node:test';
import assert from 'node:assert/strict';
import { isNews, newsTime } from '../news.js';

test('a headline says its time today, else its day, and the year when it is another', () => {
  const now = new Date(2026, 11, 29, 12);
  const utc = (d) => `${d.toISOString().slice(0, 19).replace('T', ' ')} UTC`;
  assert.match(newsTime(utc(new Date(2026, 11, 29, 9, 5)), now), /9.05/);
  assert.match(newsTime(utc(new Date(2026, 11, 27, 9)), now), /27/);
  assert.doesNotMatch(newsTime(utc(new Date(2026, 11, 27, 9)), now), /2026/);
  assert.match(newsTime(utc(new Date(2025, 5, 3, 9)), now), /2025/);
  assert.equal(newsTime(null, now), '');
  assert.equal(newsTime('soon', now), '');
});

test('News is the note with the field, whatever its title', () => {
  assert.ok(isNews({ fields: [{ name: 'coqui:headlines', text: 'true' }] }));
  assert.ok(!isNews({ title: 'News', fields: [] }));
});
