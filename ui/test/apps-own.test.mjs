import { test } from 'node:test';
import assert from 'node:assert/strict';
import { isAppsOwn } from '../apps-own.js';

test('a shipped note is the app\'s, except a template', () => {
  assert.equal(isAppsOwn({ id: 'builtin:how-to-write', content_type: 'text/vnd.rana' }), true);
  assert.equal(isAppsOwn({ id: 'builtin:template-chat', content_type: 'vnd.note-template' }), false);
  assert.equal(isAppsOwn({ id: 'n1f3', content_type: 'text/vnd.rana' }), false);
  // a title under @:/ is the user's own (a library, a journal day)
  assert.equal(isAppsOwn({ id: 'n1f3', title: '@:/lib/units', content_type: 'vnd.note-scheme' }), false);
  assert.equal(isAppsOwn(null), false);
});
