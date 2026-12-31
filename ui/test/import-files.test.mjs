import { test } from 'node:test';
import assert from 'node:assert/strict';

const { importSummary, choosePaths, importPaths } = await import('../import-files.js');

test('the summary says what was made, updated, skipped and what failed', () => {
  const applied = [
    { path: '/a/Soup.rana', action: 'new', title: 'Soup' },
    { path: '/a/Tea.rana', action: 'copy', title: 'Tea 1' },
    { path: '/a/Pie.md', action: 'update', title: 'Pie' },
    { path: '/a/Bad.txt', action: 'new', title: 'Bad', error: 'a note titled "Bad" already exists' },
  ];
  assert.equal(
    importSummary(applied, 2, ['x.txt: not UTF-8 text']),
    'Imported 2, updated 1, skipped 2 already in the vault, 2 failed (x.txt: not UTF-8 text; Bad.txt: a note titled "Bad" already exists).',
  );
  assert.equal(importSummary([], 0, []), 'Nothing to import.');
});

test('new files are imported, the same ones skipped, and nothing is asked', async () => {
  const calls = [];
  const call = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'drop_plan') return [{ path: '/f', route: 'folder' }];
    if (cmd === 'import_text_scan') {
      return [
        { path: '/f/Soup.rana', title: 'Soup', status: 'new' },
        { path: '/f/Tea.rana', title: 'Tea', status: 'same' },
      ];
    }
    return args.items.map((i) => ({ ...i, id: 'id-' + i.title }));
  };
  const done = await importPaths({ dialogEl: null, call, paths: ['/f'] });
  assert.deepEqual(calls[1], ['import_text_scan', { paths: ['/f'] }]);
  assert.deepEqual(calls[2], ['import_text_apply', { items: [{ path: '/f/Soup.rana', action: 'new', title: 'Soup' }] }]);
  assert.equal(done.openId, 'id-Soup');
  assert.equal(done.summary, 'Imported 1, skipped 1 already in the vault.');
});

test('a refused file is named, and a reference already there is opened, not made', async () => {
  const call = async (cmd) => {
    if (cmd === 'drop_plan') return [{ path: '/a/x.bin', route: 'refused', reason: 'not a kind Coqui reads' }, { path: '/a/p.pdf', route: 'source' }];
    if (cmd === 'ensure_citation') return { created: false, title: 'Paper' };
    throw new Error('unexpected ' + cmd);
  };
  const done = await importPaths({ dialogEl: null, call, paths: ['/a/x.bin', '/a/p.pdf'] });
  assert.equal(done.openId, null);
  assert.equal(done.openTitle, 'Paper');
  assert.equal(done.summary, 'Skipped 1 already in the vault, 1 failed (x.bin: not a kind Coqui reads).');
});

test('nothing chosen is no import', async () => {
  assert.deepEqual(await choosePaths(async () => null, false), []);
  assert.deepEqual(await choosePaths(async () => '/f', true), ['/f']);
});

test('a recording is transcribed into a note of its own, and that note is opened', async () => {
  const calls = [];
  const call = async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'drop_plan') return [{ path: '/a/take.m4a', route: 'recording', tag: '<audio path="/a/take.m4a"/>' }];
    if (cmd === 'import_recording') return { id: 'n1', title: 'take', created: true };
    throw new Error('unexpected ' + cmd);
  };
  const done = await importPaths({ dialogEl: null, call, paths: ['/a/take.m4a'] });
  assert.deepEqual(calls[1], ['import_recording', { path: '/a/take.m4a' }]);
  assert.equal(done.openId, 'n1');
  assert.equal(done.summary, 'Imported 1.');
});
