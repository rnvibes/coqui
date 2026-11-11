// Checks for the bugs in BUGS.md that are about the page: each one starts from the page as it is, makes
// the fake backend slow or failing, and says what it expects. A check is `[name, passed, detail]`.

import { $, $$, M, button, command, emit, escEsc, key, message, seed, setTitle, title, view, wait, editing } from './drive.js';

const calls = (...names) => M().calls.map(([c, a]) => (a.title ? `${c}:${a.title}` : c)).filter((c) => names.some((n) => c.startsWith(n)));

export async function runChecks() {
  const out = [];
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  await wait(300);

  // B-012, B-013: a slow note opened just before a fast one: the page ends on the fast one, calls in order
  seed('A', 'Aaa', 'AAAA slow');
  seed('B', 'Bbb', 'BBBB fast');
  M().delay = {
    open_note: ({ title: t }) => (t === 'Aaa' ? 300 : 0),
    render: ({ content }) => (content.includes('slow') ? 300 : 0),
  };
  M().calls.length = 0;
  await command('open Aaa');
  await command('open Bbb');
  await wait(1200);
  M().delay = {};
  check('B-012 the page shows the note asked for last', title() === 'Bbb' && view() === 'BBBB fast', { title: title(), view: view() });
  const order = calls('open_note', 'render');
  check(
    'B-013 two opens at once run one after the other',
    JSON.stringify(order) === JSON.stringify(['open_note:Aaa', 'render', 'open_note:Bbb', 'render']),
    order,
  );

  // B-013: a menu item pressed while a dialog is open is ignored
  await emit('save');
  await wait(100);
  const saveAs = () => $('dialog').open && $('dialog').textContent.startsWith('Save as vault');
  const opened = saveAs();
  M().calls.length = 0;
  emit('delete-note');
  emit('delete-vault');
  emit('new-note');
  await wait(300);
  check('B-013 menu items under an open dialog do nothing', opened && saveAs() && M().calls.length === 0, { opened, calls: M().calls.map((c) => c[0]) });
  button('Cancel').click();
  await wait(80);

  // B-014: a failing sidebar refresh says so; "no vault is open" does not
  M().fail = { list_notes: 'the database is on fire' };
  await emit('new-note');
  await wait(300);
  check('B-014 a real error is shown', message() === 'the database is on fire', message());
  M().fail = {};
  await wait(50);
  M().fail = { list_notes: 'no vault is open' };
  await emit('new-note');
  await wait(300);
  check('B-014 "no vault is open" stays quiet', message() === '', message());
  M().fail = {};

  // B-014: a failing action is shown, and the next action still runs
  if (editing()) await escEsc();
  seed('C', 'Ccc', 'c');
  key(document.body, 'i');
  await wait(80);
  setTitle('Changed');
  M().fail = { save_note: 'disk full' };
  await command('open Ccc');
  await wait(300);
  check('B-014 a failed action is shown', message() === 'disk full', message());
  M().fail = {};
  await escEsc();
  await wait(200);
  check('B-014 the next action still runs', !editing() && title() === 'Changed', { editing: editing(), title: title() });

  // B-015: Delete Vault fails and the vault is still open: stay, with the error
  M().fail = { delete_vault: 'cannot remove the file' };
  await emit('delete-vault');
  await wait(100);
  button('Delete vault').click();
  await wait(300);
  check('B-015 failed delete, vault still open: stays, with the error', message() === 'cannot remove the file' && title() === 'Changed', { message: message(), title: title() });

  // B-015: Delete Vault fails and the vault is already closed: the start screen, with the error
  M().vaultGone = true;
  await emit('delete-vault');
  await wait(100);
  button('Delete vault').click();
  await wait(500);
  check('B-015 failed delete, vault closed: the start screen, with the error', message() === 'cannot remove the file' && title() === '' && $$('aside li').length === 0, {
    message: message(),
    title: title(),
    sidebar: $$('aside li').length,
  });
  M().fail = {};
  M().vaultGone = false;
  return out;
}
