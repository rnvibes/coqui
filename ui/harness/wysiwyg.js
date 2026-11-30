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
    key($('.cm-content'), k);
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
  check('Enter in an item: the next item, with the same marks', doc().endsWith('* a\n* '), doc());
  await press('Backspace');
  check('Backspace on marks just filled in: they go, back at the end of the item', doc().endsWith('* a') && editor().state.selection.main.head === doc().length, doc());
  await press('Enter');
  type('b');
  await press('Enter');
  await press('Tab');
  check('Tab: one level in', doc().endsWith('* b\n** '), doc());
  await press('Enter');
  check('Enter in an empty item: one level out', doc().endsWith('* b\n* '), doc());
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

  // and out
  await command('wysiwyg');
  await wait(100);
  check(':wysiwyg in the editor: out of the mode, every line text', !$('.wysiwyg-page') && !$('.cm-editor').classList.contains('cm-wysiwyg') && $('.note-wysiwyg-toggle')?.getAttribute('aria-pressed') === 'false', $('.cm-editor').className);
  await escEsc();
  await wait(200);
  check('Esc Esc: back to the view, saved', !editing(), editing());
  return out;
}
