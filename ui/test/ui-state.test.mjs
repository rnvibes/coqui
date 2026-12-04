import test from 'node:test';
import assert from 'node:assert/strict';
import { createUiState, scopeOf } from '../ui-state.js';

/** An app that keeps `ui_state` rows in a Map, as `src-tauri/src/ui_state.rs` does, and says what it was asked. */
function fakeApp(initial = {}) {
  const rows = new Map(Object.entries(initial));
  const asked = [];
  const call = async (command, { scope, key, value }) => {
    asked.push([command, scope, key]);
    if (command === 'ui_state_list') return [...rows].filter(([k]) => k.startsWith(`${scope}\0`)).map(([k, v]) => [k.split('\0')[1], v]);
    if (command === 'ui_state_set') rows.set(`${scope}\0${key}`, value);
    if (command === 'ui_state_delete') rows.delete(`${scope}\0${key}`);
    return null;
  };
  return { call, rows, asked };
}

test('a vault with a file is kept under the file, a tab without one under the tab', () => {
  assert.equal(scopeOf({ path: '/notes/a.vault' }, 'tab-1'), 'vault:/notes/a.vault');
  assert.equal(scopeOf({}, 'tab-1'), 'tab:tab-1');
  assert.equal(scopeOf({ path: null }, null), 'tab:');
});

test('what the app kept is read once, then immediately, and a change is told to the app', async () => {
  const app = fakeApp({ 'vault:/a\0sidebar': '{"tab":"index"}' });
  const ui = createUiState(app.call);
  await ui.load('vault:/a');
  const state = ui.open('vault:/a');
  assert.deepEqual(state.get('sidebar'), { tab: 'index' });
  assert.equal(state.get('other', 'fallback'), 'fallback');
  state.set('sidebar', { tab: 'search' });
  assert.deepEqual(state.get('sidebar'), { tab: 'search' });
  await new Promise((r) => setImmediate(r));
  assert.equal(app.rows.get('vault:/a\0sidebar'), '{"tab":"search"}');
  state.remove('sidebar');
  assert.equal(state.get('sidebar'), undefined);
  await new Promise((r) => setImmediate(r));
  assert.equal(app.rows.has('vault:/a\0sidebar'), false);
});

test('a load never takes back what the page has set, and a bad value or a failed app is no reason to fail', async () => {
  const app = fakeApp({ 'v\0a': '1', 'v\0b': 'not json' });
  const ui = createUiState(app.call);
  const state = ui.open('v');
  state.set('a', 2); // before the load answers
  await ui.load('v');
  assert.equal(state.get('a'), 2);
  assert.equal(state.get('b', 'none'), 'none');
  const broken = createUiState(async () => { throw new Error('no app'); });
  await broken.load('v');
  broken.open('v').set('x', 1); // does not throw
  assert.equal(broken.open('v').get('x'), 1);
});
