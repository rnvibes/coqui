// The split (ui/panes.js): a second pane, which is the page again in a frame, on the same vault.
import { Vim, getCM } from '@replit/codemirror-vim';
import { $, M, click, command, editing, editor, emit, escEsc, key, message, seed, setDoc, title, view, wait } from './drive.js';

export async function runPanesChecks() {
  const out = [];
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  const app = () => $('#app');
  const frame = () => $('.pane-frame:not(.pane-gone, .pane-leaving)');
  const doc = () => (app().dataset.split ? frame()?.contentDocument : null);
  const page = () => (app().dataset.split ? frame()?.contentWindow.coquiPage : null);
  const second = () => doc()?.querySelector('#note-view')?.textContent ?? '';
  const secondTitle = () => doc()?.querySelector('input[name=title]')?.value;
  const secondEditing = () => !doc().querySelector('#note-edit').hidden;
  const secondEditor = () => doc().querySelector('#note-edit .cm-content').cmTile.view;
  const until = async (f, ms = 8000) => {
    for (const end = Date.now() + ms; Date.now() < end; await wait(40)) if (f()) return true;
    return false;
  };
  const opened = () => until(() => page() && secondTitle() !== undefined && doc().querySelector('#modeline')?.childElementCount).then(() => wait(300));
  const inSecond = async (text) => {
    key(doc().body, ':');
    await wait(30);
    const input = doc().querySelector('#app > form input');
    input.value = text;
    input.form.dispatchEvent(new (frame().contentWindow.Event)('submit', { bubbles: true, cancelable: true }));
    await wait(300);
  };
  const focus = () => app().dataset.paneFocus;
  const ctrlW = async (target, k) => {
    key(target, 'w', { ctrlKey: true });
    key(target, k);
    await wait(250);
  };
  const quits = () => M().calls.filter(([c]) => c === 'session_request_quit').length;

  await wait(300);
  if (editing()) await escEsc();
  seed('p-a', 'Alpha', 'alpha text');
  seed('p-b', 'Beta', 'beta text');
  seed('p-c', 'Gamma', 'gamma text');
  M().notes.set('p-s', { id: 'p-s', title: 'Sealed', content: 'sealed text', content_type: 'text/vnd.coqui', tags: [], fields: [], sealed: { password: 'x', open: true } });
  const listenersBefore = (window.__listeners['new-note'] || []).length;
  await command('open Alpha');
  await wait(200);

  // opening
  $('#note-view .note-split-toggle').click();
  check('the button opens a second pane', await until(frame), app().dataset);
  await opened();
  check('it is beside the first, on the same note, with the focus', app().dataset.split === 'columns' && secondTitle() === 'Alpha' && focus() === 'second', { split: app().dataset.split, title: secondTitle(), focus: focus() });
  const a = $('#note-view').getBoundingClientRect();
  const b = frame().getBoundingClientRect();
  check('the two are side by side, of one height', a.right <= b.left && Math.abs(a.width - b.width) < 12 && b.height > 300, { a, b });
  check('each has its modeline, and the second no sidebar', $('#modeline').getBoundingClientRect().right <= b.left + 1 && !doc().querySelector('.aside-left'), $('#modeline').getBoundingClientRect());
  check('opening a split locks no note', M().calls.filter(([c, x]) => c === 'lock_close' && x.noteId === null).length <= 1, M().calls.filter(([c]) => c === 'lock_close'));

  check('it was drawn before it was shown', second().includes('alpha text'), second());

  // the sidebar goes to the pane with the focus
  const row = () => $('.aside-left [data-id="p-b"]');
  await until(row);
  await click(row(), 300);
  check('the sidebar opens a note in the pane with the focus', secondTitle() === 'Beta' && title() === 'Alpha', { first: title(), second: secondTitle() });
  key(document.body, 'i');
  await wait(250);
  check('a key after a press on the sidebar is for that pane too', secondEditing() && !editing(), { first: editing(), second: secondEditing() });
  await page().preview();
  await wait(250);

  // the menu
  await emit('delete-note');
  await wait(200);
  check('a menu item is for the pane with the focus alone', doc().querySelector('dialog')?.open && !$('dialog')?.open, { first: $('dialog')?.open });
  doc().querySelector('dialog').close();
  await wait(100);

  // focus
  await ctrlW(doc().body, 'h');
  check('Ctrl-W h goes to the first', focus() === 'first', focus());
  await ctrlW(document.body, 'j');
  check('Ctrl-W j is of the other kind of split', focus() === 'first', focus());
  await ctrlW(document.body, 'l');
  check('Ctrl-W l goes to the second', focus() === 'second', focus());
  await ctrlW(doc().body, 'w');
  check('Ctrl-W w goes to the other', focus() === 'first', focus());
  key(document.body, 'i');
  await wait(250);
  const before = focus();
  await ctrlW($('#note-edit .cm-content'), 'l');
  check('Ctrl-W is not the panes’ while typing', focus() === before, focus());
  key($('#note-edit .cm-content'), 'Escape');
  Vim.handleKey(getCM(editor()), '<Esc>', 'user');
  await wait(500);
  await ctrlW($('#note-edit .cm-content'), 'l');
  check('Ctrl-W l in the editor, in normal mode, goes to the second', focus() === 'second', focus());
  await ctrlW(doc().body, 'h');
  await escEsc();

  // one note in both
  page().openNote('Alpha');
  await until(() => secondTitle() === 'Alpha');
  await wait(200);
  key(document.body, 'i');
  await wait(250);
  setDoc('alpha changed');
  check('what is written in one is in the other once it is saved', await until(() => second().includes('alpha changed'), 5000), second());
  check('and the writing goes on where it was', editing() && focus() === 'first', { editing: editing(), focus: focus() });
  await escEsc();
  await inSecond('edit Alpha');
  secondEditor().dispatch({ changes: { from: 0, insert: 'second: ' } });
  await until(() => view().includes('second: alpha changed'), 5000);
  check('and the other way round', view().includes('second: alpha changed'), view());
  key(document.body, 'i');
  await wait(250);
  setDoc('second: alpha changed\nfirst wrote this');
  await until(() => secondEditor().state.doc.toString().includes('first wrote'), 5000);
  check('two editors on one note follow each other', secondEditor().state.doc.toString() === 'second: alpha changed\nfirst wrote this', secondEditor().state.doc.toString());
  secondEditor().dispatch({ changes: { from: 0, insert: 'X ' } });
  await wait(2200);
  check('with no question asked', M().notes.get('p-a').content === 'X second: alpha changed\nfirst wrote this' && !$('dialog').open && !doc().querySelector('dialog').open, M().notes.get('p-a').content);
  await escEsc();

  // a locked note
  await page().preview();
  page().openNote('Sealed');
  await command('open Sealed');
  await until(() => view().includes('sealed text') && second().includes('sealed text'));
  await command('lock-now');
  check('locked in one, it is locked in the other', await until(() => !second().includes('sealed text') && doc().querySelector('.note-locked')), second());

  // an unlocked note is locked though the other pane holds one that cannot be saved
  M().notes.get('p-s').sealed.open = true;
  await command('open Sealed');
  await until(() => view().includes('sealed text'));
  page().openNote('Gamma');
  await until(() => secondTitle() === 'Gamma');
  await inSecond('edit Gamma');
  secondEditor().dispatch({ changes: { from: 0, insert: 'unsaved ' } });
  M().fail.save_note = 'the disk is full';
  await command('lock-now');
  await wait(400);
  check('a note that cannot be saved in one pane does not keep one open in the other', !view().includes('sealed text') && !M().notes.get('p-s').sealed.open, view());
  delete M().fail.save_note;
  secondEditor().dispatch({ changes: { from: 0, to: 8, insert: '' } });
  await page().preview();

  // closing: the first, with :q, and the second takes its place
  page().openNote('Gamma');
  await until(() => secondTitle() === 'Gamma');
  await command('open Beta');
  await wait(250);
  await ctrlW(document.body, 'l');
  await ctrlW(doc().body, 'h');
  const asked = quits();
  await command('q');
  await until(() => !frame());
  await wait(300);
  check(':q closes the first pane, and the note of the second stays', title() === 'Gamma' && !app().dataset.split && quits() === asked, { title: title(), quits: quits() - asked });
  await wait(700);
  check('a closed pane is gone, and listens no more', !$('.pane-frame') && (window.__listeners['new-note'] || []).length === listenersBefore, (window.__listeners['new-note'] || []).length);

  // :sp, with a title, and the second closed from inside it
  await command('sp Beta');
  await until(frame);
  await opened();
  await until(() => secondTitle() === 'Beta');
  const top = $('#note-view').getBoundingClientRect();
  const under = frame().getBoundingClientRect();
  check(':sp Title opens it under the first', app().dataset.split === 'rows' && secondTitle() === 'Beta' && title() === 'Gamma' && top.bottom <= under.top && Math.abs(under.width - top.width) < 2, { title: secondTitle(), top, under });
  await ctrlW(doc().body, 'k');
  check('Ctrl-W k goes up', focus() === 'first', focus());
  await command('vsp');
  await wait(100);
  check(':vsp turns it', app().dataset.split === 'columns', app().dataset.split);
  await ctrlW(document.body, 'l');
  await inSecond('q');
  await until(() => !frame());
  check(':q in the second closes that', !frame() && title() === 'Gamma' && quits() === asked, title());

  // the button keeps the note with the focus, with what is being written in it
  await wait(600);
  await command('vsp "Beta"');
  await until(frame);
  await opened();
  await until(() => secondTitle() === 'Beta');
  await inSecond('edit Beta');
  secondEditor().dispatch({ changes: { from: 9, insert: ' more' }, selection: { anchor: 14 } });
  doc().querySelector('.note-edit-head .note-split-toggle').click();
  await until(() => !frame());
  await until(() => editing());
  await wait(300);
  check('the button in the second keeps its note, still in the editor, where the cursor was', title() === 'Beta' && editing() && editor().state.selection.main.head === 14 && M().notes.get('p-b').content === 'beta text more', { title: title(), editing: editing(), head: editor()?.state.selection.main.head, text: M().notes.get('p-b').content });
  await escEsc();

  // logging out saves both
  await wait(600);
  await command('vsp Gamma');
  await until(frame);
  await opened();
  await until(() => secondTitle() === 'Gamma');
  await inSecond('edit Gamma');
  secondEditor().dispatch({ changes: { from: 0, insert: 'kept ' } });
  await window.coquiPage.prepare();
  check('what the shell asks to be saved is saved in both', M().notes.get('p-c').content === 'kept gamma text', M().notes.get('p-c').content);
  await ctrlW(doc().body, 'h');
  key(document.body, 'i');
  await wait(250);
  Vim.handleEx(getCM(editor()), 'only');
  await until(() => !frame());
  check(':only in the editor closes the other pane', !frame() && title() === 'Beta', title());
  await wait(600);
  if (editing()) await escEsc();

  // :w "Title"
  await command('open Beta');
  await wait(250);
  await command('w "Beta  two"');
  await wait(300);
  check(':w "Title" saves the note under it', M().notes.get('p-b').title === 'Beta  two', M().notes.get('p-b').title);
  await command('w "Alpha"');
  await wait(300);
  check(':w of a title that is taken says so, and leaves the title', M().notes.get('p-b').title === 'Beta  two' && title() === 'Beta  two' && message().includes('already exists'), { title: title(), message: message() });
  await command('close');
  await wait(200);
  key(document.body, 'i');
  await wait(250);
  setDoc('new words');
  Vim.handleEx(getCM(editor()), 'w "From Vim"');
  await wait(400);
  const made = [...M().notes.values()].find((n) => n.title === 'From Vim');
  check(':w "Title" in the editor names a new note, and the writing goes on', made?.content === 'new words' && editing() && title() === 'From Vim', { made, title: title() });
  const n = M().calls.filter(([c]) => c === 'save_note').length;
  Vim.handleEx(getCM(editor()), 'w');
  await wait(200);
  check(':w alone still only saves', M().calls.filter(([c]) => c === 'save_note').length === n && title() === 'From Vim', title());
  await escEsc();
  return out;
}
