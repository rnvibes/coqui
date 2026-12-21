// WYSIWYG mode and the keys that write a Rana note (ui/wysiwyg.js): lists that go on, Backspace that opens the block
// above again, Scheme mode in an `@(`, and the toggle in the note bar and the toolbar. A check is `[name, passed, detail]`.

import { $, $$, command, editor, escEsc, key, seed, wait, editing } from './drive.js';

export async function runWysiwygChecks() {
  const out = [];
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  const doc = () => editor().state.doc.toString();
  const type = (text) => {
    const at = editor().state.selection.main.head;
    editor().dispatch({ changes: { from: at, insert: text }, selection: { anchor: at + text.length }, userEvent: 'input.type' });
  };
  const press = async (k, ms = 30) => {
    const shift = k.startsWith('Shift-');
    key($('.cm-content'), shift ? k.slice(6) : k, { shiftKey: shift });
    await wait(ms);
  };
  const page = () => $('.wysiwyg-page')?.textContent ?? null;
  await wait(300);

  seed('WY', 'Writing', '# Title\n\nFirst paragraph');
  await command('open Writing');
  await wait(200);
  const toggle = $('#note-view .note-wysiwyg');
  check('note bar: a WYSIWYG toggle for a Rana note', toggle && !toggle.hidden, toggle?.outerHTML);
  toggle.click();
  await wait(300);
  check('toggle: into the editor, in WYSIWYG mode, the cursor at the end', editing() && $('.cm-editor').classList.contains('cm-wysiwyg') && editor().state.selection.main.head === doc().length, { editing: editing(), head: editor().state.selection.main.head });
  check('toolbar: its toggle is pressed', $('.note-wysiwyg-toggle')?.getAttribute('aria-pressed') === 'true', $('.note-wysiwyg-toggle')?.outerHTML);
  check('the heading is drawn, the paragraph being written is text', page()?.includes('Title') && !page().includes('First') && $$('.cm-line').some((l) => l.textContent === 'First paragraph'), { page: page(), lines: $$('.cm-line').map((l) => l.textContent) });

  // a list goes on by itself
  type('\n\n* a');
  await press('Enter');
  check('Enter in an item: the next item, its marks and no space', doc().endsWith('* a\n*'), doc());
  await press('Backspace');
  check('Backspace on bare marks: one mark goes', doc().endsWith('* a\n'), doc());
  type('* b');
  await press('Enter');
  await press('Tab');
  check('Tab on bare marks: one level in, the cursor after them', doc().endsWith('* b\n**') && editor().state.selection.main.head === doc().length, doc());
  await press('Enter');
  check('Enter in an empty item: one level out', doc().endsWith('* b\n*'), doc());
  await press('Enter');
  check('Enter in an empty item at the top: out of the list, a blank line after it', doc().endsWith('* a\n* b\n\n'), doc());
  await wait(300);
  check('the list is done: it is drawn, and nothing is text', page()?.includes('* b') && editor().state.selection.main.head === doc().length, page());
  await press('Backspace');
  await wait(300);
  check('Backspace at the start: the block above is text again', doc().endsWith('* a\n* b\n') && !page()?.includes('* b'), { doc: doc(), page: page() });

  // Scheme mode
  type('\nText @(+ 1 (* 2 ');
  await wait(100);
  check('@( still open: Scheme mode', $('.cm-editor').classList.contains('cm-scheme-mode'), $('.cm-editor').className);
  const colours = $$('.cm-rainbow').map((s) => s.textContent + (s.className.match(/cm-rainbow-(\d)/)?.[1] ?? ''));
  check('its parentheses are coloured by depth', JSON.stringify(colours) === '["(0","(1"]', colours);
  await press('Enter');
  check('Enter in an expression is a newline', doc().endsWith('(* 2 \n'), doc());
  type('3))');
  await wait(100);
  check('closed: Scheme mode is over', !$('.cm-editor').classList.contains('cm-scheme-mode'), $('.cm-editor').className);

  // a table is filled in from the keyboard
  const head = () => editor().state.selection.main.head;
  const lineStart = () => editor().state.doc.lineAt(head()).from;
  const before = () => doc()[head() - 1];
  type('\n\n| `a|b` | c |');
  await press('Enter');
  check('Enter after a lone row: it is the header, the dashes and an empty row come under it', doc().endsWith('| `a|b` | c |\n|-------|---|\n|       |   |') && head() === lineStart() + 2, { doc: doc(), at: head() - lineStart() });
  type('x');
  await press('Tab');
  check('Tab: the next cell, after the space that opens it', doc().endsWith('| x      |   |') && head() === lineStart() + 11, { doc: doc(), at: head() - lineStart() });
  type('y');
  await press('Tab');
  check('Tab in the last cell of the table: a new row, as wide as the one above', doc().endsWith('| x      | y  |\n|        |    |') && head() === lineStart() + 2, { doc: doc(), at: head() - lineStart() });
  await press('Shift-Tab');
  check('Shift-Tab in the first cell: the last cell of the row above', before() === 'y', { doc: doc(), at: head() });
  await press('Shift-Tab');
  check('Shift-Tab: the cell before, the cursor after its text', before() === 'x', { doc: doc(), at: head() });
  editor().dispatch({ selection: { anchor: doc().indexOf('| c |') + 3 } });
  await press('Tab');
  check('Tab at the end of the header: over the dashes, to the first cell below', before() === 'x', { doc: doc(), at: head() });
  const was = doc();
  await press('Enter');
  check('Enter in a cell that is not the last: the same cell of the row below, nothing written', doc() === was && head() === lineStart() + 2 && editor().state.doc.lineAt(head()).number === editor().state.doc.lines, { doc: doc(), at: head() });
  await press('Enter');
  check('Enter in a blank row at the bottom: out of the table, with the blank line that ends it', doc().endsWith('| x      | y  |\n\n') && head() === doc().length, doc());

  // and out
  await command('wysiwyg');
  await wait(100);
  check(':wysiwyg in the editor: out of the mode, every line text', !$('.wysiwyg-page') && !$('.cm-editor').classList.contains('cm-wysiwyg') && $('.note-wysiwyg-toggle')?.getAttribute('aria-pressed') === 'false', $('.cm-editor').className);
  await escEsc();
  await wait(200);
  check('Esc Esc: back to the view, saved', !editing(), editing());
  return out;
}
