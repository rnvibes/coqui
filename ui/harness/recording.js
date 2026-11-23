// The recording: drives the page through its everyday flows and records what it looks like after
// each step. `expected.json` is the same recording made earlier; the suite passes when they match
// (ids are replaced by <id>, since they are new every time).
//
// Change the page on purpose? Run `?suite=recording&record=1` and read the diff of expected.json.

import { $, $$, M, button, click, editor, emit, escEsc, key, setDoc, setTitle, wait } from './drive.js';

function describeFocus() {
  const a = document.activeElement;
  if (!a || a === document.body) return 'body';
  const dialog = a.closest('dialog');
  if (dialog && !dialog.open) return 'body'; // focus left in a dialog that has closed is not focus
  return `${a.tagName.toLowerCase()}${a.name ? `[${a.name}]` : ''}${a.placeholder ? `[${a.placeholder}]` : ''}${a.closest('.cm-editor') ? '(editor)' : ''}`;
}

function snapshot(label) {
  const view = $('#note-view');
  const edit = $('#note-edit');
  const dialog = $('dialog');
  const commandLine = $$('#app > form').find((f) => f.firstChild?.textContent === ':');
  const out = {
    label,
    viewHidden: view.hidden,
    editHidden: edit.hidden,
    viewHtml: view.innerHTML,
    title: $('input[name=title]')?.value,
    type: $('select[name=content_type]')?.value,
    modeline: $('#modeline').textContent,
    message: $('p[role=alert]').textContent,
    sidebar: $$('.notes-list-aside li').map((li) => (li.classList.contains('current') ? `${li.textContent} [current]` : `${li.textContent} [link]`)),
    dialog: dialog.open ? dialog.textContent.replace(/\s+/g, ' ').slice(0, 90) : null,
    commandLineOpen: commandLine ? !commandLine.hidden : null,
    toolbarHidden: edit.children[3]?.hidden,
    tags: edit.children[2]?.textContent,
    fields: $$('input', edit.children[5] || edit)
      .filter((i) => i.placeholder === '' || i.value)
      .map((i) => i.value)
      .join('|'),
    editorDoc: $('.cm-content')?.cmTile?.view ? editor().state.doc.toString() : null,
    focus: describeFocus(),
    calls: M().calls.map(([c, a]) => (c === 'save_note' ? `${c}:${JSON.stringify(a.note)}` : c === 'get_note' || c === 'open_note' ? `${c}:${JSON.stringify(a)}` : c)),
  };
  M().calls.length = 0;
  return out;
}

const clickSidebar = async (text) => {
  const a = $$('aside a').find((x) => x.textContent === text);
  if (!a) throw new Error(`no sidebar link ${text}`);
  await click(a);
};

export async function runRecording() {
  const out = [];
  const step = (label) => out.push(snapshot(label));
  await wait(200);
  step('start: a blank scratch note');

  key(document.body, 'i');
  await wait(80);
  step('i: into the editor, insert mode');

  setTitle('First');
  setDoc('Hello <link to="Other"/> world');
  await wait(40);
  step('typed a title and text (edit mode)');

  await escEsc();
  step('Esc Esc: saved and back to the view');

  await click($('#note-view a.missing'));
  step('clicked a missing link: a promised note, in the editor');

  setDoc('other body');
  await wait(40);
  await escEsc();
  step('wrote it and left: two notes in the sidebar');

  await clickSidebar('First');
  step('opened First from the sidebar');

  await emit('new-note');
  await wait(80);
  step('File > New Note: blank, in the editor, on the title');

  await clickSidebar('First');
  step('left that blank new note for First: nothing saved for it');

  key(document.body, ':');
  await wait(60);
  step(': opens the command line');
  const commandInput = $$('#app > form input')[0];
  commandInput.value = 'open Oth';
  commandInput.form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  await wait(150);
  step(':open Oth opens Other');

  key(document.body, ':');
  await wait(60);
  $$('#app > form input')[0].value = 'nonsense';
  $$('#app > form input')[0].form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  await wait(100);
  step(':nonsense is not a command');

  key(document.body, 'i');
  await wait(80);
  const tagInput = $('input[placeholder="Press enter to confirm tag…"]');
  tagInput.value = 'x';
  key(tagInput, 'Enter');
  $('input[placeholder="Key"]').value = 'dose';
  $('input[placeholder="Value"]').value = '5';
  await click(button('+ ADD'));
  step('in the editor: added a tag and a field');
  await escEsc();
  step('left: tag and field saved');

  await emit('delete-note');
  await wait(80);
  step('Delete Note: asks first (Cancel focused)');
  await click(button('Cancel'));
  step('Cancel: nothing deleted');
  await emit('delete-note');
  await wait(80);
  await click(button('Delete note'));
  step('Delete note: gone, a blank note shown');

  await clickSidebar('First');
  key(document.body, 'i');
  await wait(60);
  setTitle('Dup');
  await escEsc();
  await emit('new-note');
  await wait(80);
  setTitle('Dup');
  setDoc('second');
  await escEsc();
  step('a title that is taken: the error, and still in the editor');
  setTitle('Dup two');
  await escEsc();
  step('renamed: saved');

  await emit('save');
  await wait(80);
  step('Cmd+S on scratch: the save-as dialog');
  await click(button('Cancel'));

  if ($('#note-edit').hidden) key(document.body, 'i');
  await wait(60);
  const typeSelect = $('select[name=content_type]');
  typeSelect.value = 'text/plain';
  typeSelect.dispatchEvent(new Event('change', { bubbles: true }));
  step('type changed to plain text: the toolbar goes');
  await escEsc();
  step('saved as plain text');

  await emit('delete-vault');
  await wait(80);
  step('Delete Vault: asks first');
  await click(button('Delete vault'), 250);
  step('Delete vault: back to a fresh scratch note');
  return out;
}
