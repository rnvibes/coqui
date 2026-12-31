import { test } from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

// only the pure parts are tested: what they import is stood in for
register('data:text/javascript,' + encodeURIComponent(`export async function resolve(s, c, n) {
  return s.startsWith('@tauri-apps/') ? { url: 'data:text/javascript,export class Channel {} export const invoke=null,save=null', shortCircuit: true } : n(s, c);
}`));
const { restoredName, sizeText } = await import('../backups.js');

test('a backup is offered beside its vault under the time it was made', () => {
  assert.equal(restoredName('/a b/notes.vault.db', '2026-11-24T14:30:05Z'), '/a b/notes 2026-11-24 1430.vault.db');
  assert.equal(restoredName('/x.y/notes', '2026-11-24T14:30:05Z'), '/x.y/notes 2026-11-24 1430');
});

test('sizes are in KB or MB', () => {
  assert.deepEqual([sizeText(3), sizeText(2048), sizeText(3400000)], ['1 KB', '2 KB', '3.2 MB']);
});
