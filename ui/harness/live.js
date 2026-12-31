// Live mode (ui/live.js) in the real page: marks hidden away from the cursor, boxes that tick, links that are followed.
// A check is `[name, passed, detail]`.

import { $, $$, command, editor, escEsc, key, seed, title, wait, editing } from './drive.js';

export async function runLiveChecks() {
  const out = [];
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  const doc = () => editor().state.doc.toString();
  const lines = () => $$('#note-edit .cm-line').map((l) => l.textContent);
  const cursor = async (at) => {
    editor().dispatch({ selection: { anchor: at } });
    await wait(30);
  };
  const press = (el, init = {}) => {
    const { x, y } = el.getBoundingClientRect();
    const at = { bubbles: true, cancelable: true, button: 0, detail: 1, clientX: x + 2, clientY: y + 4, view: window, ...init };
    el.dispatchEvent(new MouseEvent('mousedown', { ...at, buttons: 1 }));
    return () => el.dispatchEvent(new MouseEvent('mouseup', at));
  };
  await wait(300);

  const SRC = '# Heading\n\nSome **bold** and [[a label|Other]] and [[Nowhere]].\n\n+ one\n+ two\n* [ ] todo\n\n> quoted\n\nend';
  seed('LV', 'Lively', SRC);
  seed('OT', 'Other', 'The other note');
  await command('open Lively');
  await wait(200);
  // the lock: one button, in the same corner, closed over the page and open over the editor
  const locked = () => $('#note-view .note-edit-lock');
  const unlocked = () => $('#note-edit .note-edit-lock');
  const shows = (b) => Boolean(b) && b.getBoundingClientRect().width > 0 && getComputedStyle(b).opacity === '1';
  check('the lock is shown over the page, closed', shows(locked()) && Boolean(locked().querySelector('.ph-lock-simple')) && !shows(unlocked()), locked()?.outerHTML);
  check('and it does not fade with the bar', !locked().closest('.note-bar'), null);
  locked().click();
  await wait(300);
  check('unlocked: the note is edited in place, its marks hidden', editing() && $('#note-edit .cm-editor').classList.contains('cm-live') && shows(unlocked()) && Boolean(unlocked().querySelector('.ph-lock-simple-open')), $('#note-edit .cm-editor')?.className);
  editor().dispatch({ changes: { from: doc().length, insert: ' typed' }, userEvent: 'input.type' });
  unlocked().click();
  await wait(400);
  check('locked again: what was written is saved and read', !editing() && $('#note-view').textContent.includes('end typed') && shows(locked()), $('#note-view').textContent);
  await command('edit Lively');
  await wait(200);
  editor().dispatch({ changes: { from: doc().length - 6, to: doc().length }, userEvent: 'delete' });
  await escEsc();
  await wait(300);
  await command('edit Lively');
  await wait(200);
  check('a note is edited in live mode unless it was turned off', $('#note-edit .cm-editor')?.classList.contains('cm-live'), $('#note-edit .cm-editor')?.className);
  await escEsc();
  await wait(200);
  await command('live');
  await wait(300);
  check(':live from the view: into the editor, in live mode', editing() && $('#note-edit .cm-editor').classList.contains('cm-live'), $('#note-edit .cm-editor')?.className);
  await cursor(doc().length);
  check('the marks are hidden', JSON.stringify(lines().filter(Boolean)) === JSON.stringify(['Heading', 'Some bold and a label and Nowhere.', '1.one', '2.two', 'todo', 'quoted', 'end']), lines());
  check('the text is as it was', doc() === SRC, doc());
  check('the bold is bold', parseInt(getComputedStyle($('.cm-live-strong')).fontWeight, 10) >= 600 && $('.cm-live-strong').textContent === 'bold', $('.cm-live-strong')?.outerHTML);
  const inside = $('#note-edit .cm-content').getBoundingClientRect().left;
  check('bullets, numbers and boxes are inside the editor', $$('.cm-live-bullet').length === 3 && $$('.cm-live-bullet').every((b) => b.getBoundingClientRect().left >= inside), $$('.cm-live-bullet').map((b) => b.getBoundingClientRect().left - inside));
  check('a heading is drawn larger', parseFloat(getComputedStyle($('.cm-live-h1')).fontSize) > parseFloat(getComputedStyle($('#note-edit .cm-content')).fontSize), $('.cm-live-h1')?.outerHTML);
  await cursor(SRC.indexOf('bold'));
  check('the cursor in the bold: its marks are text, and no others', lines().includes('Some **bold** and a label and Nowhere.'), lines());
  await cursor(doc().length);

  $('.cm-live-bullet input').click();
  await wait(50);
  check('a click on a box ticks it in the text', doc() === SRC.replace('[ ]', '[x]') && $('.cm-live-bullet input').checked, doc());
  check('the cursor stays where it was', editor().state.selection.main.head === doc().length, editor().state.selection.main.head);
  $('.cm-live-bullet input').click();
  await wait(50);
  check('and again unticks it', doc() === SRC && !$('.cm-live-bullet input').checked, doc());

  // the marks do not come out from under a pressed pointer
  const bold = $('.cm-live-strong');
  const release = press(bold);
  await wait(50);
  check('button down on the bold: nothing moves yet', lines().includes('Some bold and a label and Nowhere.'), lines());
  release();
  await wait(50);
  check('button up: its marks are text', lines().includes('Some **bold** and a label and Nowhere.'), lines());
  await cursor(doc().length);

  const link = () => $$('.cm-live-link').find((l) => l.textContent === 'a label');
  press(link(), { altKey: true })();
  await wait(100);
  check('Alt-click on a link: still in the note', editing() && title() === 'Lively', title());
  await cursor(doc().length);
  press(link())();
  await wait(400);
  check('a click on a link opens its note', $('#note-view').textContent.includes('The other note'), $('#note-view').textContent.slice(0, 200));

  // it stays on for the next note, and gives way to WYSIWYG mode
  await command('edit Lively');
  await wait(300);
  check('it is still on in the next note edited', $('#note-edit .cm-editor').classList.contains('cm-live'), $('#note-edit .cm-editor')?.className);
  await command('wysiwyg-old');
  await wait(300);
  check('WYSIWYG mode has the editor while it is on', $('#note-edit .cm-editor').classList.contains('cm-wysiwyg') && !$('#note-edit .cm-editor').classList.contains('cm-live'), $('#note-edit .cm-editor')?.className);
  await command('wysiwyg-old');
  await wait(300);
  check('and live mode comes back after it', $('#note-edit .cm-editor').classList.contains('cm-live'), $('#note-edit .cm-editor')?.className);

  await cursor(doc().length);
  const nowhere = $$('.cm-live-link').find((l) => l.textContent === 'Nowhere');
  press(nowhere)();
  await wait(400);
  check('a link to no note starts it', editing() && title() === 'Nowhere', title());

  await command('edit Lively');
  await wait(100);
  await command('live');
  await wait(100);
  check(':live in the editor turns it off: every mark is text', !$('#note-edit .cm-editor').classList.contains('cm-live'), $('#note-edit .cm-editor')?.className);
  await escEsc();
  await wait(200);

  // what an @(...), a {{...}} and an image show, in place of their text
  const PARTS = 'Sum @(+ 1 2) here\n\n{{Other}}\n\n@(define x 1)\n\n@(oops)\n\n<image note="Pic"/>\n\nend';
  seed('PT', 'Parts', PARTS);
  await command('open Parts');
  await wait(200);
  await command('live');
  await cursor(doc().length);
  await wait(300);
  const part = (text) => $$('.cm-live-part').find((p) => p.textContent.includes(text));
  check('an expression is drawn as its value, in its line', lines().includes('Sum 3 here'), lines());
  check('a note included is drawn as a block', part('The other note')?.localName === 'div' && !lines().some((l) => l.includes('{{')), $('#note-edit .cm-content').innerHTML);
  check('an image is drawn', Boolean($('.cm-live-part img[alt=Pic]')), $('#note-edit .cm-content').innerHTML);
  check('one that shows nothing stays text', lines().includes('@(define x 1)'), lines());
  check('one that fails says why', part('failed')?.querySelector('.error'), $('#note-edit .cm-content').innerHTML);
  check('the text is as it was', doc() === PARTS, doc());

  part('3').click();
  await wait(50);
  check('a click on it opens its text, the cursor in it', lines().includes('Sum @(+ 1 2) here') && editor().state.selection.main.head === PARTS.indexOf('@(') + 2, { lines: lines(), head: editor().state.selection.main.head });
  const asked = window.__mock.liveAsked;
  const two = PARTS.indexOf('2)');
  editor().dispatch({ changes: { from: two, to: two + 1, insert: '40' }, selection: { anchor: two + 2 }, userEvent: 'input.type' });
  await wait(600);
  check('nothing runs while it is written', window.__mock.liveAsked === asked && lines().includes('Sum @(+ 1 40) here'), { asked, now: window.__mock.liveAsked, lines: lines() });
  check('and the rest stay drawn', Boolean(part('The other note')), lines());
  await cursor(doc().length);
  await wait(300);
  check('the cursor out of it: it runs, and its new value is drawn', window.__mock.liveAsked === asked + 1 && lines().includes('Sum 41 here'), { asked: window.__mock.liveAsked, lines: lines() });
  await cursor(0);
  await cursor(doc().length);
  await wait(200);
  check('moving about asks nothing again', window.__mock.liveAsked === asked + 1, window.__mock.liveAsked);

  // the keys go into a drawn block, from either side
  const at = doc().indexOf('{{Other}}');
  await cursor(at - 1);
  key($('#note-edit .cm-content'), 'ArrowDown');
  await wait(50);
  check('down goes into a drawn block', editor().state.selection.main.head === at && lines().includes('{{Other}}'), editor().state.selection.main.head);
  await cursor(doc().indexOf('@(define') + 1);
  key($('#note-edit .cm-content'), 'ArrowUp');
  key($('#note-edit .cm-content'), 'ArrowUp');
  await wait(50);
  check('and up', editor().state.selection.main.head === at + '{{Other}}'.length, editor().state.selection.main.head);
  await cursor(at - 1);
  key($('#note-edit .cm-content'), 'Escape');
  await wait(600); // (a second Esc within 400 ms would leave the editor)
  const lineNow = () => editor().state.doc.lineAt(editor().state.selection.main.head).number;
  const walked = [];
  for (const k of ['j', 'j', 'k', 'k']) {
    key($('#note-edit .cm-content'), k);
    await wait(50);
    walked.push(lineNow());
  }
  check("Vim's j and k stop at a drawn block", walked.join() === '3,4,3,2', walked);
  key($('#note-edit .cm-content'), '2');
  key($('#note-edit .cm-content'), 'j');
  await wait(50);
  check('a count counts the lines of a drawn block', lineNow() === 4, lineNow());
  await cursor(at - 1);
  const before = doc();
  key($('#note-edit .cm-content'), 'd');
  key($('#note-edit .cm-content'), 'j');
  await wait(50);
  check('dj above a drawn block deletes that line and the block, and no more', doc() === before.slice(0, at - 1) + before.slice(at + '{{Other}}\n'.length), doc());
  key($('#note-edit .cm-content'), 'u');
  await wait(500);
  check('and u brings them back', doc() === before, doc());
  key($('#note-edit .cm-content'), 'i');
  await cursor(doc().length);

  const whole = doc();
  editor().dispatch({ changes: { from: 0, to: whole.length } });
  editor().dispatch({ changes: { from: 0, insert: whole }, selection: { anchor: whole.length } });
  await wait(700);
  check('text taken out and put back at once is drawn again', Boolean(part('The other note')), lines());

  part('The other note').querySelector('p').click();
  await wait(50);
  check('a click on an included note opens its {{...}}', lines().includes('{{Other}}'), lines());
  await cursor(doc().length);
  part('The other note').querySelector('a').click();
  await wait(400);
  check('a link in one is followed', title() === 'Other' || $('#note-view').textContent.includes('The other note'), title());
  await command('edit Parts');
  await wait(300);
  check('and it is back in the next edit, plain text or not the last time', $('#note-edit .cm-editor').classList.contains('cm-live'), $('#note-edit .cm-editor').className);
  const source = $('#note-edit .note-source');
  source.click();
  await wait(100);
  check('the source button: every part is text', !$('.cm-live-part') && lines().includes('{{Other}}') && source.getAttribute('aria-pressed') === 'true', lines());
  const numbers = $$('#note-edit .cm-lineNumbers .cm-gutterElement').filter((n) => n.offsetHeight > 0);
  const off = $$('#note-edit .cm-line').map((l, i) => Math.abs(numbers[i]?.getBoundingClientRect().top - l.getBoundingClientRect().top));
  check('each line has its number beside it', off.length > 1 && off.every((d) => d < 4), off);
  source.click();
  await wait(500);
  check('and again: the page', Boolean($('.cm-live-part')) && source.getAttribute('aria-pressed') === 'false', lines());
  const sel = editor().state.selection.main.head;
  const written = doc();
  key($('#note-edit .cm-content'), 'I', { metaKey: true, shiftKey: true, keyCode: 73 });
  await wait(200);
  check('Cmd+Shift+I does the same: the text, the cursor and the words as they were', !$('.cm-live-part') && editor().state.selection.main.head === sel && doc() === written, lines());
  key($('#note-edit .cm-content'), 'I', { metaKey: true, shiftKey: true, keyCode: 73 });
  await wait(500);
  check('and back', Boolean($('.cm-live-part')) && doc() === written && $('#modeline').textContent.includes('INSERT'), $('#modeline').textContent);
  editor().dispatch({ selection: { anchor: 0, head: 1 } });
  key($('#note-edit .cm-content'), 'i', { metaKey: true });
  await wait(100);
  check('Cmd+I is still italic', doc() !== written && $('#note-edit .cm-editor').classList.contains('cm-live'), doc().slice(0, 20));
  key($('#note-edit .cm-content'), 'i', { metaKey: true });
  await wait(100);
  await escEsc();
  await wait(300);
  // Enter in an item: the next one is at its indent at once, and stays there as it is written
  const LIST = '* one\n** two\n*** three';
  seed('LI', 'Listed', LIST);
  await command('edit Listed');
  await wait(300);
  await cursor(doc().length);
  const last = () => $$('#note-edit .cm-line').at(-1);
  const indent = (l) => ({ pad: getComputedStyle(l).paddingLeft, left: Math.round(rangeLeft(l)) });
  const rangeLeft = (l) => {
    const r = document.createRange();
    r.selectNodeContents(l);
    return r.getClientRects()[0].left;
  };
  const three = indent(last());
  key($('#note-edit .cm-content'), 'Enter', { keyCode: 13 });
  await wait(30);
  const bare = indent(last());
  check('Enter in an item: the next is at its indent at once', doc() === `${LIST}\n***` && JSON.stringify(bare) === JSON.stringify(three), { doc: doc(), three, bare });
  editor().dispatch({ changes: { from: doc().length, insert: ' x' }, selection: { anchor: doc().length + 2 }, userEvent: 'input.type' });
  await wait(100);
  check('and stays there as it is written', JSON.stringify(indent(last())) === JSON.stringify(three), { three, now: indent(last()) });
  await escEsc();
  await wait(300);
  await command('open Parts');
  await wait(300);
  $('#note-view .note-source').click();
  await wait(300);
  check('from the page, it opens the text', editing() && !$('.cm-live-part') && lines().includes('{{Other}}'), lines());
  await escEsc();
  await wait(300);
  key(document.body, 'i');
  await wait(300);
  check('and i opens the page', editing() && $('#note-edit .cm-editor').classList.contains('cm-live'), $('#note-edit .cm-editor').className);
  await escEsc();
  await wait(200);

  // blocks: a table, maths, code, a rule and a tag, each in place of its text
  const TABLE = '| Drug | Dose |\n|---|---|\n| A | 1 g |\n| B | 2 g |';
  const BLOCKS = `Euler: $e^{i\\pi}$ and <mark>marked</mark>\n\n${TABLE}\n\n$$\n\\frac{a}{b}\n$$\n\n\`\`\`js\nlet a = 1;\n\`\`\`\n\n---\n\n<well>\nIn a well @(+ 1 2)\n</well>\n\nend`;
  seed('BL', 'Blocks', BLOCKS);
  await command('open Blocks');
  await wait(200);
  await command('live');
  await cursor(doc().length);
  await wait(400);
  const content = $('#note-edit .cm-content');
  const at2 = (text) => doc().indexOf(text);
  const typed = () => editor().state.selection.main.head;
  check('a table is drawn as one', content.querySelectorAll('.cm-live-part-block td').length === 4 && !lines().some((l) => l.startsWith('|')), lines());
  check('maths is set, in a line and as a block', content.querySelectorAll('span.math .katex').length === 1 && content.querySelectorAll('div.math .katex-display').length === 1, content.innerHTML);
  check('a fence is its code', content.querySelector('.cm-live-part pre code')?.textContent === 'let a = 1;' && !lines().some((l) => l.includes('```')), lines());
  check('a rule and a tag are drawn', Boolean(content.querySelector('.cm-live-part hr') && content.querySelector('.cm-live-part .well') && content.querySelector('.cm-live-part mark')), content.innerHTML);
  check('the text of the blocks is as it was', doc() === BLOCKS, doc());

  [...content.querySelectorAll('td')].find((c) => c.textContent === '2 g').click();
  await wait(50);
  check('a click on a cell opens the table with the cursor in that cell', typed() === at2('2 g') && lines().includes('| B | 2 g |'), { head: typed(), want: at2('2 g') });
  check('and the other blocks stay drawn', content.querySelectorAll('.cm-live-part-block').length === 4, content.querySelectorAll('.cm-live-part-block').length);
  editor().dispatch({ changes: { from: typed(), to: typed() + 1, insert: '7' }, userEvent: 'input.type' });
  await wait(50);
  await cursor(doc().length);
  await wait(500);
  check('it is drawn again with what was written', [...content.querySelectorAll('td')].at(-1)?.textContent === '7 g', lines());

  await cursor(at2('In a well'));
  await wait(50);
  check('the cursor in a tag: its text, with the parts in it drawn', lines().includes('<well>') && lines().includes('In a well 3'), lines());

  await cursor(at2('| Drug') - 1);
  key(content, 'ArrowDown');
  await wait(50);
  check('down goes into a table', typed() === at2('| Drug'), typed());
  await cursor(at2('| Drug') - 1);
  key(content, 'Escape');
  await wait(600);
  const wholeBlocks = doc();
  key(content, 'd');
  key(content, 'j');
  await wait(50);
  check('dj above a drawn table takes its first line and no more', doc() === wholeBlocks.replace('\n\n| Drug | Dose |', ''), doc());
  key(content, 'u');
  await wait(500);
  check('and u brings it back, drawn', doc() === wholeBlocks, doc());
  key(content, 'i');
  await cursor(0);
  await wait(50);
  await escEsc();
  await wait(200);
  check('Esc Esc: back to the view, saved', !editing(), editing());

  // a row typed at the end of a table: the table is text while it is written, not its last drawing with the new
  // text beside it, until the backend has caught up
  const ROWS = 'Rows\n\n| a | b |\n|---|---|\n| 1 | 2 |';
  seed('TR', 'Rowed', ROWS);
  await command('edit Rowed');
  await wait(400);
  check('the table at the end is drawn while the cursor is away from it', Boolean($('#note-edit .cm-live-part-block table')), lines());
  await cursor(ROWS.length);
  await wait(400);
  const drawnTable = () => Boolean($('#note-edit .cm-live-part table'));
  const typeAt = (insert) => editor().dispatch({ changes: { from: doc().length, insert }, selection: { anchor: doc().length + insert.length }, userEvent: 'input.type' });
  typeAt('\n|');
  await wait(20);
  const afterEnter = { drawn: drawnTable(), lines: lines() };
  typeAt(' 5');
  await wait(20);
  const afterTyping = { drawn: drawnTable(), lines: lines() };
  check('a new row under the last: the table stays text', !afterEnter.drawn && afterEnter.lines.includes('|'), afterEnter);
  check('and as the row is typed, nothing is drawn beside it', !afterTyping.drawn && afterTyping.lines.includes('| 5'), afterTyping);
  await wait(400);
  check('once the backend has caught up, it is still text where the cursor is', !drawnTable() && lines().includes('| 5'), lines());
  await escEsc();
  await wait(200);

  // subscript and superscript are drawn as they are read, their marks hidden, and are text again where the cursor is
  const CHEM = 'You can write CO,,2,, here.\n\nOk, So HCO,,3,,^^-^^ shows.\n\nNot \\,,this\\,,.\n\nend';
  seed('CH', 'Chemistry', CHEM);
  await command('edit Chemistry');
  await wait(300);
  await cursor(CHEM.length);
  const sized = (q) => $$(`#note-edit ${q}`).map((e) => [e.textContent, parseFloat(getComputedStyle(e).fontSize) < parseFloat(getComputedStyle($('#note-edit .cm-content')).fontSize)]);
  check('sub and superscript: their marks are hidden', lines().includes('You can write CO2 here.') && lines().includes('Ok, So HCO3- shows.'), lines());
  check('and they are drawn smaller, below and above the line', JSON.stringify(sized('.cm-live-subscript')) === JSON.stringify([['2', true], ['3', true]]) && JSON.stringify(sized('.cm-live-superscript')) === JSON.stringify([['-', true]]), { sub: sized('.cm-live-subscript'), sup: sized('.cm-live-superscript') });
  check('an escaped mark is the mark as text', lines().includes('Not ,,this,,.'), lines());
  await cursor(CHEM.indexOf('3,,') + 1);
  check('the cursor in one: its marks are text, and no others', lines().includes('Ok, So HCO,,3,,- shows.'), lines());
  check('the text is as it was', doc() === CHEM, doc());
  await escEsc();
  await wait(200);
  return out;
}
