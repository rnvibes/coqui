import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cleanTitle, isUnder, lastPart, titleCleanups, titleUnder } from '../title-spacing.js';

test('a slash is written one way: tight or spaced, whatever spacing it had', () => {
  for (const t of ['Earth 2736/Nazghul/Ranks', 'Earth 2736 / Nazghul / Ranks', 'Earth 2736 /Nazghul  /  Ranks', ' Earth 2736/ Nazghul/Ranks ']) {
    assert.equal(cleanTitle(t, '/', 'tight'), 'Earth 2736/Nazghul/Ranks', t);
    assert.equal(cleanTitle(t, '/', 'spaced'), 'Earth 2736 / Nazghul / Ranks', t);
  }
  assert.equal(cleanTitle('Plain', '/', 'spaced'), 'Plain');
});

test('a hyphen inside a word or a date is not a mark; one with a space beside it is', () => {
  assert.equal(cleanTitle('well-known 2026-12-11', '-', 'spaced'), 'well-known 2026-12-11');
  assert.equal(cleanTitle('Coqui source - a', '-', 'tight'), 'Coqui source-a');
  assert.equal(cleanTitle('Coqui source -a', '-', 'spaced'), 'Coqui source - a');
  assert.equal(cleanTitle('2026-12-11 -  Meeting', '-', 'spaced'), '2026-12-11 - Meeting');
});

test('cleaning twice changes nothing more', () => {
  for (const [t, d] of [['a / b/c', '/'], ['a - b -c', '-'], ['x-y - z', '-']]) {
    for (const s of ['tight', 'spaced']) {
      const once = cleanTitle(t, d, s);
      assert.equal(cleanTitle(once, d, s), once, `${t} ${s}`);
    }
  }
});

test('the app’s own titles, empty parts, other marks are left whole', () => {
  assert.equal(cleanTitle('@:/ui/sidebar', '/', 'spaced'), '@:/ui/sidebar');
  assert.equal(cleanTitle('https://example.org/a', '/', 'spaced'), 'https://example.org/a');
  assert.equal(cleanTitle('a//b', '/', 'spaced'), 'a//b');
  assert.equal(cleanTitle('/a', '/', 'spaced'), '/a');
  assert.equal(cleanTitle('a - ', '-', 'tight'), 'a - ');
  assert.equal(cleanTitle('a : b', ':', 'tight'), 'a : b');
  assert.equal(cleanTitle('a / b', '', 'tight'), 'a / b');
});

test('a vault’s renames leave locked, media and system notes, and never take a title', () => {
  const n = (id, title, extra = {}) => ({ id, title, ...extra });
  const { renames, taken } = titleCleanups(
    [
      n('1', 'A / B'),
      n('2', 'A/C'),
      n('3', 'L / X', { locked: true }),
      n('4', 'img / x.png', { media: true }),
      n('5', 'S / Y', { system: true }),
      n('builtin:z', 'Z / Z'),
      n('6', 'D / E'),
      n('7', 'D/E'),
      n('8', 'F / G'),
      n('9', 'F /G'),
    ],
    '/',
    'tight',
  );
  assert.deepEqual(renames, [{ id: '1', from: 'A / B', to: 'A/B' }, { id: '8', from: 'F / G', to: 'F/G' }]);
  assert.deepEqual(taken, ['D / E', 'F /G']);
});

test('a note under another starts with its path, the mark written as the setting says', () => {
  assert.equal(titleUnder('A/B/C', '/'), 'A/B/C/');
  assert.equal(titleUnder('A / B', '/', 'tight'), 'A/B/');
  assert.equal(titleUnder('A/B', '/', 'spaced'), 'A / B / ');
  assert.equal(titleUnder('Plain', '/'), 'Plain/');
  assert.equal(titleUnder('A:B', ':', 'spaced'), 'A:B:');
});

test('the last part of a path, and none for a title that is not one', () => {
  assert.equal(lastPart('A/B/C', '/'), 'C');
  assert.equal(lastPart('A / B / C d ', '/'), 'C d');
  assert.equal(lastPart('A/B/', '/'), null);
  assert.equal(lastPart('Plain', '/'), null);
  assert.equal(lastPart('A/B', ''), null);
});

test('a title is under another when the delimiter comes next, however it is spaced', () => {
  assert.ok(isUnder('A/B', 'A', '/'));
  assert.ok(isUnder('A / B', 'A', '/'));
  assert.ok(!isUnder('A', 'A', '/'));
  assert.ok(!isUnder('A/', 'A', '/'));
  assert.ok(!isUnder('AB/C', 'A', '/'));
  assert.ok(!isUnder('A/B', 'A', ''));
});
