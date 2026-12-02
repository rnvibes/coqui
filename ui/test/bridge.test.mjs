import { test } from 'node:test';
import assert from 'node:assert/strict';
import { scopedMedia } from '../bridge.js';

test('an image of a note or of a keyring is asked of its own vault', () => {
  assert.equal(scopedMedia('media://localhost/note/abc', 'v1'), 'media://localhost/note/abc?vaultId=v1');
  assert.equal(scopedMedia('media://localhost/sealed/abc', 'v1'), 'media://localhost/sealed/abc?vaultId=v1');
  assert.equal(scopedMedia('http://media.localhost/sealed/a%20b', 'v1'), 'http://media.localhost/sealed/a%20b?vaultId=v1');
  // once is enough
  const once = scopedMedia('media://localhost/sealed/abc', 'v1');
  assert.equal(scopedMedia(once, 'v1'), once);
});

test('anything else is left as it is', () => {
  assert.equal(scopedMedia('media://localhost/file/%2Ftmp%2Fa.png', 'v1'), 'media://localhost/file/%2Ftmp%2Fa.png');
  assert.equal(scopedMedia('https://example.org/note/1', 'v1'), 'https://example.org/note/1');
  assert.equal(scopedMedia('media://localhost/sealed/abc', null), 'media://localhost/sealed/abc');
  assert.equal(scopedMedia(null, 'v1'), null);
});
