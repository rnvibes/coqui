// Checks for known bugs that are about the page: each one starts from the page as it is, makes
// the fake backend slow or failing, and says what it expects. A check is `[name, passed, detail]`.

import { EditorView } from 'codemirror';
import { ensureSyntaxTree } from '@codemirror/language';
import { startCompletion, currentCompletions } from '@codemirror/autocomplete';
import { redo, undo } from '@codemirror/commands';
import { Vim, getCM } from '@replit/codemirror-vim';
import { $, $$, M, button, panel, byTitleIn, command, editor, emit, escEsc, key, message, seed, setDoc, setTitle, title, view, wait, editing } from './drive.js';

const calls = (...names) => M().calls.map(([c, a]) => (a.title ? `${c}:${a.title}` : c)).filter((c) => names.some((n) => c.startsWith(n)));

export async function runChecks() {
  const out = [];
  window.__checks = out; // what has run so far, for when a step throws and the rest never runs
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  await wait(300);

  // the toolbar: a button with an icon for each inline format; one wraps the selection in its tag
  key(document.body, 'i');
  await wait(300);
  const bar = $$('#note-edit .note-edit-toolbar button[aria-label]').filter((b) => b.querySelector('i.ph'));
  const labels = bar.map((b) => b.getAttribute('aria-label'));
  check(
    'toolbar: one icon button for each inline format, marks then tags',
    JSON.stringify(labels) === '["Bold","Italic","Underline","Strikethrough","Monospace","Small","Highlight","Subscript","Superscript","Inserted"]',
    labels,
  );
  setDoc('a word here');
  editor().dispatch({ selection: { anchor: 2, head: 6 } });
  bar.find((b) => b.getAttribute('aria-label') === 'Highlight').click();
  await wait(50);
  check('toolbar: Highlight wraps the selection in <mark>', editor().state.doc.toString() === 'a <mark>word</mark> here', editor().state.doc.toString());
  bar.find((b) => b.getAttribute('aria-label') === 'Highlight').click();
  await wait(50);
  check('toolbar: and a second press takes it off', editor().state.doc.toString() === 'a word here', editor().state.doc.toString());
  // Extract is offered for a selection across marks and a wrapped line, found in the text between its marks
  if (editing()) await escEsc();
  seed('M', 'Marked', 'plain **bold** text and\nwrapped _it_ end');
  await command('open Marked');
  await wait(250);
  $('#note-view .note-body').innerHTML = '<p>plain <strong>bold</strong> text and wrapped <em>it</em> end</p>';
  const pickAcross = async (a, ao, b, bo) => {
    const rg = document.createRange();
    rg.setStart(a, ao);
    rg.setEnd(b, bo);
    window.getSelection().removeAllRanges();
    window.getSelection().addRange(rg);
    $('#note-view .note-body').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 9, clientY: 9 }));
    await wait(50);
    const has = $$('.context-menu > button').some((b2) => b2.textContent.trim() === 'Extract');
    $('.context-menu')?.hidePopover();
    return has;
  };
  const pp = $('#note-view .note-body p');
  check('context menu: Extract for a selection across bold', await pickAcross(pp.firstChild, 2, pp.querySelector('strong').firstChild, 4), 'no Extract');
  check('context menu: Extract for a selection over a wrapped line and italics', await pickAcross(pp.childNodes[2], 1, pp.querySelector('em').firstChild, 2), 'no Extract');
  window.getSelection().removeAllRanges();
  M().notes.delete('M');
  await command('close');
  await wait(100);

  // right-click on the page: New Note, New Tagged Note, Copy, Copy To, Export To, Delete; Extract only with text selected; none in the editor
  if (editing()) await escEsc();
  seed('L', 'Light', 'one two three\n\nfour two five');
  await command('open Light');
  await wait(200);
  const ctx = () => $$('.context-menu > button');
  const rightClick = async (target) => {
    target.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 40 }));
    await wait(50);
  };
  await rightClick($('#note-view .note-body'));
  check('context menu: no Extract without a selection', ctx().map((b) => b.textContent.trim()).join() === 'Back,Forward,New Note,New Tagged Note,Copy,Copy To,Export To,Delete', ctx().map((b) => b.textContent));
  $('.context-menu')?.hidePopover();
  // where the system says `contextmenu` on the press, the menu waits for the release
  const body = $('#note-view .note-body');
  body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, button: 2, clientX: 40, clientY: 40 }));
  body.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: 40, clientY: 40 }));
  await wait(50);
  const onPress = ctx().length;
  body.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 2, clientX: 40, clientY: 40 }));
  await wait(50);
  check('context menu: it opens on the release of the button, not the press', onPress === 0 && ctx().length === 8, { onPress, onRelease: ctx().length });
  $('.context-menu')?.hidePopover();
  const para =[...$('#note-view .note-body').querySelectorAll('p')][1];
  const sr = document.createRange();
  sr.setStart(para.firstChild, 5);
  sr.setEnd(para.firstChild, 8);
  window.getSelection().removeAllRanges();
  window.getSelection().addRange(sr);
  const press = new MouseEvent('mousedown', { bubbles: true, cancelable: true, button: 2, clientX: 40, clientY: 40 });
  para.dispatchEvent(press);
  await rightClick(para);
  para.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, button: 2 }));
  await wait(50);
  check('context menu: the right press and the menu leave the selection as it was', press.defaultPrevented && window.getSelection().toString() === 'two', { prevented: press.defaultPrevented, selected: window.getSelection().toString() });
  check('context menu: Extract is in with text selected', ctx().some((b) => b.textContent.trim() === 'Extract'), ctx().map((b) => b.textContent));
  $('.context-menu')?.hidePopover();
  window.getSelection().removeAllRanges();
  await rightClick($('#note-view .note-body'));
  // Copy To and Export To open a menu beside them, on hover; a choice there closes both
  const sub = () => $$('.context-submenu > button').map((b) => b.textContent.trim());
  const item = (label) => ctx().find((b) => b.textContent.trim() === label);
  item('Copy To').dispatchEvent(new MouseEvent('mouseenter'));
  await wait(50);
  check('context menu: Copy To offers Markdown, Org, HTML and PNG', sub().join() === 'Markdown,Org,HTML,PNG' && $('.context-menu').matches(':popover-open'), sub());
  item('Export To').dispatchEvent(new MouseEvent('mouseenter'));
  await wait(50);
  check('context menu: Export To offers the same, each asking where, and only one submenu is open', sub().join() === 'Markdown…,Org…,HTML…,PNG…' && $$('.context-submenu').length === 1, sub());
  M().calls.length = 0;
  $$('.context-submenu > button').find((b) => b.textContent.trim() === 'Org…').click();
  await wait(150);
  const exported = M().calls.find((c) => c[0] === 'export_note')?.[1];
  check('context menu: Export To ▸ Org writes the note as Org, where the user picks, and says where', !$('.context-menu') && exported?.to === 'org' && exported.content === M().notes.get('L').content && exported.contentType === 'text/vnd.rana' && message().includes('/tmp/Light.org'), { exported, message: message() });
  await rightClick($('#note-view .note-body'));
  item('Copy To').click();
  await wait(50);
  check('context menu: a press on Copy To opens it too, with the first of it focused', document.activeElement?.textContent.trim() === 'Markdown', document.activeElement?.textContent);
  key(document.activeElement, 'ArrowLeft');
  await wait(50);
  check('context menu: the left arrow closes the submenu, back on Copy To, and leaves the menu open', !$('.context-submenu') && document.activeElement === item('Copy To') && $('.context-menu')?.matches(':popover-open'), document.activeElement?.textContent);
  item('Copy To').click();
  await wait(50);
  M().calls.length = 0;
  M().delay.copy_view_png = () => 300; // the page is measured while its picture is being taken
  $$('.context-submenu > button').find((b) => b.textContent.trim() === 'PNG').click();
  await wait(100);
  const area = M().calls.find((c) => c[0] === 'copy_view_png')?.[1]?.area;
  const r = $('#note-view').getBoundingClientRect();
  const holds = (b) => area && b.left >= area.x && b.top >= area.y && b.right <= area.x + area.width && b.bottom <= area.y + area.height;
  const textBox = $('#note-view .note-body p').getBoundingClientRect();
  const meta = $('#note-view .note-meta').getBoundingClientRect();
  const headerBar = $('#note-view > note > header').getBoundingClientRect();
  check('context menu: Copy To ▸ PNG takes what is drawn of the note, its text and its footer, within the view', area && holds(meta) && area.y <= textBox.top && area.x >= r.left && area.x + area.width <= r.right, { area, meta, view: r });
  check('context menu: and not the empty page around it: the header bar, the room between the text and the footer, and under it', area && area.y >= headerBar.bottom && meta.top - textBox.bottom < 200 && area.y + area.height <= meta.bottom + 24.5, { area, headerBar, text: textBox, meta });
  await wait(300);
  delete M().delay.copy_view_png;
  check('context menu: and then the footer is back at the foot of the view', !$('#note-view').classList.contains('pictured') && message() === 'Copied the note as PNG.', message());
  await rightClick($('#note-view .note-body'));
  item('Delete').click();
  await wait(150);
  check('context menu: Delete asks in a modal before it deletes', $('dialog[open]') && M().notes.has('L'), 'no dialog');
  $('dialog[open] button[type=button]')?.click();
  await wait(100);
  key(document.body, 'i');
  await wait(200);
  await rightClick($('#note-edit'));
  check('context menu: none in the editor', !$('.context-menu'), 'a menu opened');
  await escEsc();
  // the footer's type chip lists what the note can be converted to, and converting asks first
  await wait(200);
  const typeChip = () => $$('.note-meta-label').find((l) => l.textContent === 'type')?.nextElementSibling.querySelector('button');
  typeChip()?.click();
  await wait(50);
  check('convert: the type chip of a Rana note offers Markdown', ctx().map((b) => b.textContent.trim()).join() === 'Convert to Markdown', ctx().map((b) => b.textContent));
  ctx()[0]?.click();
  await wait(400);
  check('convert: choosing it rewrites the text, changes the type and saves, with no question', M().notes.get('L').content_type === 'text/markdown' && M().notes.get('L').content.startsWith('MD:one two'), M().notes.get('L'));
  typeChip()?.click();
  await wait(50);
  check('convert: and the Markdown note offers Rana', ctx().map((b) => b.textContent.trim()).join() === 'Convert to Rana', ctx().map((b) => b.textContent));
  $('.context-menu')?.hidePopover();
  // New Tagged Note: a blank note in the editor, tagged with this note's title, whether or not this note has tags,
  // and titled under it, as titles are a tree split at / unless another mark is picked
  await rightClick($('#note-view .note-body'));
  const newTagged = ctx().find((b) => b.textContent.trim() === 'New Tagged Note');
  check('context menu: New Tagged Note is on for a note with no tags', newTagged && !newTagged.disabled && M().notes.get('L').tags.length === 0, newTagged?.disabled);
  newTagged?.click();
  await wait(200);
  check('context menu: New Tagged Note starts a note tagged with this note’s title, under it in the tree', editing() && title() === 'Light/' && !!$('button[title="Remove Light"]'), { editing: editing(), title: title() });
  await escEsc();
  M().notes.delete('L');
  await command('close');
  await wait(100);

  // Back and Forward: the notes the window was on, each where it was read to; a deleted one is passed over
  const long = Array.from({ length: 80 }, (_, i) => `line ${i}`).join('\n\n');
  seed('B1', 'First stop', long);
  seed('B2', 'Second stop', 'two');
  seed('B3', 'Third stop', 'three');
  const go = async (label) => {
    await rightClick($('#note-view .note-body'));
    const b = item(label);
    const off = b.disabled;
    if (off) $('.context-menu')?.hidePopover();
    else b.click();
    await wait(200);
    return !off;
  };
  await command('open First stop');
  await wait(200);
  $('#note-view').scrollTop = 300;
  const readTo = $('#note-view').scrollTop;
  await command('open Second stop');
  await wait(200);
  await command('open Third stop');
  await wait(200);
  check('back and forward: nothing is ahead of a note just opened', !(await go('Forward')) && title() === 'Third stop', title());
  await go('Back');
  check('back and forward: Back shows the note before', title() === 'Second stop', title());
  await go('Back');
  check('back and forward: and the one before it, where it was read to', title() === 'First stop' && readTo > 0 && $('#note-view').scrollTop === readTo, { title: title(), top: $('#note-view').scrollTop, readTo });
  await go('Forward');
  check('back and forward: Forward goes on again', title() === 'Second stop', title());
  M().notes.delete('B3');
  check('back and forward: a note that is gone is passed over, and the note on show stays', (await go('Forward')) && title() === 'Second stop' && !(await go('Forward')), title());
  for (const id of ['B1', 'B2']) M().notes.delete(id);
  await command('close');
  await wait(100);

  // News: the headlines under the note; new ones never move a line being read; Keep makes a note
  const heads = () => $$('.headlines .headline').map((h) => h.textContent);
  const hl = (id, t) => ({ id, title: t, link: `https://example.org/${id}`, published: '2026-03-16 14:30:00 UTC', source: 'Paper' });
  await command('news');
  await wait(250);
  check('news: with no headlines it says how to have some', $('.headlines-empty') && title() === 'News', view());
  M().nextHeadlines = [hl('h1', 'One <b>bold</b>'), hl('h2', 'Two')];
  await command('news');
  await wait(250);
  check('news: the first are drawn as they come, as text and not HTML', heads().join('|') === 'One <b>bold</b>|Two' && !$('.headlines b'), heads());
  $('.headline-keep').focus();
  M().nextHeadlines = [hl('h3', 'Three'), hl('h1', 'One <b>bold</b>')];
  M().delay.fetch_headlines = () => 200;
  await command('news');
  await wait(120);
  $('.headline-keep').focus();
  await wait(300);
  delete M().delay.fetch_headlines;
  check('news: a line being read is not moved by new ones', heads().join('|') === 'One <b>bold</b>|Two', heads());
  document.activeElement.blur();
  await command('news');
  await wait(250);
  check('news: which are there the next time', heads().join('|') === 'Three|One <b>bold</b>', heads());
  M().calls.length = 0;
  $('.headlines .headline').click();
  await wait(50);
  check('news: a headline opens in the browser, once', M().calls.filter((c) => c[0] === 'open_external').map((c) => c[1].url).join() === 'https://example.org/h3', M().calls);
  $('.headline-keep').click();
  await wait(100);
  check('news: Keep makes a note of it and the button goes', M().notes.has('h3') && $$('.headline-keep').length === 1 && $('.headlines li').classList.contains('kept'), [...M().notes.keys()]);
  $('.headlines .headline').click();
  await wait(250);
  check('news: and its line then opens the note', title() === 'Three', title());
  M().notes.set('fd', { id: 'fd', title: 'A feed', content: '', content_type: 'text/vnd.rana', tags: ['feed'], fields: [{ name: 'url', text: 'https://example.org/feed.xml' }] });
  await command('open A feed');
  await wait(250);
  $('.feed-news').click();
  await wait(100);
  check('news: a feed is put in News from its note', M().newsFeeds.has('fd') && $('.feed-news').getAttribute('aria-pressed') === 'true', $('.feed-bar')?.textContent);
  for (const id of ['news', 'h3', 'fd']) M().notes.delete(id);
  await command('close');
  await wait(100);

  // a path being typed in an <image> is completed from the folder; Tab takes one, and a folder opens the list again
  setDoc('<image path="/Pi');
  editor().dispatch({ selection: { anchor: editor().state.doc.length } });
  startCompletion(editor());
  await wait(200);
  const offered = currentCompletions(editor().state).map((c) => c.label);
  check('paths: the folder is listed as the path is typed, folders first', JSON.stringify(offered) === '["Pics/","Pic.PNG"]', offered);
  key($('.cm-content'), 'Tab');
  await wait(400);
  check('paths: Tab takes the first, a folder is closed with / and its list opens', editor().state.doc.toString() === '<image path="/Pics/' && currentCompletions(editor().state).map((c) => c.label).join() === 'a.png', { doc: editor().state.doc.toString(), next: currentCompletions(editor().state).map((c) => c.label) });
  setDoc('plain /Pi');
  editor().dispatch({ selection: { anchor: editor().state.doc.length } });
  startCompletion(editor());
  await wait(150);
  check('paths: nothing is offered outside a media tag', currentCompletions(editor().state).length === 0, currentCompletions(editor().state).map((c) => c.label));
  setDoc('');

  // a percent width is of the page, and the button stays in the image's corner (not the page's)
  seed('W', 'Wide', '<image path="/pics/wide.png" alt="w" width="50%"/>');
  await command('open Wide');
  await wait(200);
  const wideBox = $('#note-view .importable');
  const pageWidth = $('#note-view').clientWidth;
  const wide = wideBox.getBoundingClientRect();
  const wideButton = $('button.import-image', wideBox).getBoundingClientRect();
  check(
    'import: width="50%" is half the page, with the button in the image\'s upper right corner',
    Math.abs(wide.width - pageWidth / 2) < pageWidth * 0.08 && wideButton.right <= wide.right && wideButton.right > wide.right - 30 && wideButton.top >= wide.top && wideButton.top < wide.top + 30,
    { box: wide.width, page: pageWidth, right: [wideButton.right, wide.right], top: [wideButton.top, wide.top] },
  );

  // a draft script: its text in a box with a button; pressing it writes the text under the script and switches the script off
  seed('D', 'Draft', 'before\n\n<script draft>\n| a | b |\n|---|---|\n| 1 | 2 |\n</script>\n\nafter');
  await command('open Draft');
  await wait(200);
  const draftBox = $('#note-view div.draft');
  const bakeButton = draftBox && $('button.draft-bake', draftBox);
  check(
    'draft: the script is drawn as a box with the text it made and a button to keep it',
    draftBox && bakeButton && $('pre', draftBox).textContent.startsWith('| a | b |') && getComputedStyle(draftBox).borderTopStyle === 'solid' && bakeButton.querySelector('i.ph-check'),
    $('#note-view').innerHTML,
  );
  bakeButton.click();
  await wait(250);
  const baked = M().notes.get('D').content;
  check(
    'draft: pressing it writes the text under the script and switches the script off, and the box is gone',
    baked.includes('<script draft disabled>') && baked.includes('</script>\n\n| a | b |\n|---|---|\n| 1 | 2 |') && baked.endsWith('\n\nafter') && !$('#note-view div.draft'),
    { baked, view: $('#note-view').innerHTML },
  );
  M().notes.delete('D');

  // the journal: `:journal` is the day's note, made only when something is written in it; an interstitial log takes entries
  M().today = '2026-11-18';
  M().clock = '09:31';
  seed('Z', 'Elsewhere', 'plain');
  await command('journal');
  await wait(200);
  check(
    'journal: :journal shows today as an unsaved note with the title and a log with its box',
    title() === '2026/11/18' && !byTitleIn('2026/11/18') && $('#note-view table.interstitial-log tr.interstitial-entry [data-log-note] .cm-content') && $$('#note-view table.interstitial-log tr').length === 1,
    { title: title(), view: $('#note-view').innerHTML },
  );
  await command('open Elsewhere');
  await wait(200);
  check('journal: leaving a day nobody wrote in leaves no note behind', !byTitleIn('2026/11/18'), [...M().notes.values()].map((n) => n.title));
  await command('journal');
  await wait(200);
  const logBox = $('#note-view [data-log-note] .cm-content');
  const logEditor = EditorView.findFromDOM(logBox);
  const logHeight = logEditor.dom.getBoundingClientRect().height;
  const lineHeight = logEditor.defaultLineHeight;
  check('journal: the note editor has three visible lines and no toolbar', Math.abs(logHeight - (3 * lineHeight + 8)) < 2 && !logEditor.dom.closest('td').querySelector('.edit-toolbar'), { logHeight, lineHeight });
  logEditor.dispatch({ changes: { from: 0, insert: '**bold** @( + 1 2)' }, selection: { anchor: 17 } });
  key(logBox, 'Enter', { shiftKey: true });
  check('journal: Shift+Enter adds a line without submitting', logEditor.state.doc.lines === 2 && !byTitleIn('2026/11/18'), logEditor.state.doc.toString());
  await wait(100);
  const logTree = ensureSyntaxTree(logEditor.state, logEditor.state.doc.length, 100);
  check('journal: markup and embedded Scheme use the note grammars and highlighting', logTree.toString().includes('Strong') && logTree.resolveInner(14, 1).name === 'Number' && logBox.querySelector('span[class]'), { tree: logTree.toString(), html: logBox.innerHTML });
  EditorView.findFromDOM(logBox).dispatch({ changes: { from: 0, to: EditorView.findFromDOM(logBox).state.doc.length, insert: 'stand-up ran long' } });
  key(logBox, 'Enter');
  key(logBox, 'Enter'); // a repeated press while saving must not log twice
  await wait(300);
  const day = byTitleIn('2026/11/18');
  check(
    'journal: Enter logs the entry under the minute, the note is saved with its tag, and the log shows it with the box ready',
    day && JSON.stringify(day.tags) === '["Journal"]' && day.fields.some((f) => f.name === 'icon') && day.fields.find((f) => f.name === '09:31')?.text === 'stand-up ran long' && $('#note-view td.interstitial-time:not(.interstitial-now)')?.textContent === '9:31' && $('#note-view tr:not(.interstitial-entry) td.interstitial-text')?.textContent === 'stand-up ran long' && document.activeElement === $('#note-view [data-log-note] .cm-content') && EditorView.findFromDOM($('#note-view [data-log-note] .cm-content')).state.doc.length === 0,
    { day, view: $('#note-view').innerHTML },
  );
  const entryRow = $('#note-view table.interstitial-log tr:first-child');
  const clock = $('td.interstitial-now', entryRow);
  check(
    'journal: the box is the first row, above the entries, under a live clock with a colon of its own; the other times are plain',
    entryRow && entryRow.classList.contains('interstitial-entry') && $('[data-log-note] .cm-content', entryRow) && /^\d{1,2}:\d\d$/.test(clock.textContent) && clock.querySelector('.clock-colon') && getComputedStyle(clock.querySelector('.clock-colon')).animationName === 'clock-blink' && !$('td.interstitial-time:not(.interstitial-now) .clock-colon', $('#note-view')) && $$('#note-view table.interstitial-log tr')[1].querySelector('td.interstitial-time').textContent === '9:31',
    $('#note-view table.interstitial-log')?.outerHTML,
  );
  const again = $('#note-view [data-log-note] .cm-content');
  EditorView.findFromDOM(again).dispatch({ changes: { from: 0, to: EditorView.findFromDOM(again).state.doc.length, insert: 'and another\n**still here**' } });
  key(again, 'Enter');
  await wait(300);
  check('journal: a multiline entry in the same minute is added intact to that minute', byTitleIn('2026/11/18').fields.find((f) => f.name === '09:31')?.text === 'stand-up ran long\n\nand another\n**still here**' && $$('#note-view td.interstitial-time:not(.interstitial-now)').length === 1, byTitleIn('2026/11/18').fields);
  M().clock = '10:05';
  const withList = $('#note-view [data-log-note] .cm-content');
  EditorView.findFromDOM(withList).dispatch({ changes: { from: 0, to: EditorView.findFromDOM(withList).state.doc.length, insert: '* [ ] call back' } });
  key(withList, 'Enter');
  await wait(300);
  const tick = $('#note-view td.interstitial-text input[type=checkbox]');
  check('journal: a checklist entry has a box that belongs to its field', tick && tick.dataset.taskField === '10:05', $('#note-view').innerHTML);
  tick.click();
  await wait(300);
  check('journal: ticking the box rewrites the text of that entry', byTitleIn('2026/11/18').fields.find((f) => f.name === '10:05').text === '* [x] call back' && $('#note-view td.interstitial-text input[type=checkbox]')?.checked, byTitleIn('2026/11/18').fields);
  // the buttons under the times: the box's choose how it is written in, an entry's open it in its place
  const tool = (row, n) => $$('.interstitial-tools button', row)[n];
  const boxRow = () => $('#note-view tr.interstitial-entry');
  const entryOf = (name) => $(`#note-view tr[data-log-entry="${name}"]`);
  const draft = (row) => EditorView.findFromDOM($('.cm-content', row));
  const textOf = (name) => byTitleIn('2026/11/18').fields.find((f) => f.name === name)?.text;
  const wasLive = Boolean($('.cm-live', boxRow()));
  tool(boxRow(), 1).click();
  check('journal: the box is written in as the page looks, and as plain text with </>', wasLive && !$('.cm-live', boxRow()) && tool(boxRow(), 1).getAttribute('aria-pressed') === 'true', boxRow().outerHTML);
  tool(boxRow(), 0).click();
  draft(boxRow()).dispatch({ changes: { from: 0, insert: 'half written' } });
  tool(entryOf('09:31'), 1).click();
  await wait(100);
  check('journal: </> opens an entry in its place as its text', draft(entryOf('09:31')).state.doc.toString() === textOf('09:31') && !$('.cm-live', entryOf('09:31')), entryOf('09:31').outerHTML);
  key($('.cm-content', entryOf('09:31')), 'Escape');
  check('journal: Escape leaves the entry as it was', !$('.cm-content', entryOf('09:31')) && textOf('09:31').startsWith('stand-up'), entryOf('09:31').outerHTML);
  tool(entryOf('09:31'), 0).click();
  await wait(100);
  const richEntry = Boolean($('.cm-live', entryOf('09:31')));
  draft(entryOf('09:31')).dispatch({ changes: { from: 0, to: draft(entryOf('09:31')).state.doc.length, insert: 'stand-up, short' } });
  key($('.cm-content', entryOf('09:31')), 'Enter');
  await wait(300);
  check('journal: the pencil opens an entry as it looks, Enter keeps it under its own time, and what is in the box stays', richEntry && textOf('09:31') === 'stand-up, short' && !$('.cm-content', entryOf('09:31')) && draft(boxRow()).state.doc.toString() === 'half written', $('#note-view').innerHTML);
  tool(entryOf('09:31'), 1).click();
  await wait(100);
  draft(entryOf('09:31')).dispatch({ changes: { from: 0, insert: 'mine: ' } });
  byTitleIn('2026/11/18').fields.find((f) => f.name === '09:31').text = 'theirs';
  key($('.cm-content', entryOf('09:31')), 'Enter');
  await wait(300);
  check('journal: an entry changed meanwhile is not written over, and the edit is still there', textOf('09:31') === 'theirs' && message().includes('changed') && draft(entryOf('09:31')).state.doc.toString() === 'mine: stand-up, short', { message: message(), text: textOf('09:31') });
  key($('.cm-content', entryOf('09:31')), 'Escape');
  const timeFont = (cell) => getComputedStyle(cell).fontFamily;
  check('journal: the times are fixed-width', timeFont($('td.interstitial-time', entryOf('09:31'))).includes('mono') && timeFont($('td.interstitial-now', boxRow())).includes('mono'), timeFont($('td.interstitial-now', boxRow())));
  await command('journal 2026-11-20');
  await wait(200);
  check('journal: a date opens that day', title() === '2026/11/20', title());
  await command('journal 20th');
  await wait(100);
  check('journal: a bad date says how to write one', message().includes('YYYY-MM-DD') && title() === '2026/11/20', message());
  await command('journal');
  await wait(200);
  check('journal: and today again is the note that was made', title() === '2026/11/18' && $$('#note-view td.interstitial-time:not(.interstitial-now)').length === 2, title());
  // sort="descending" puts the latest entry first, and the box stays at the top
  M().notes.set('S', { id: 'S', title: 'Sorted', content: '<interstitial-log sort="descending"/>', content_type: 'text/vnd.rana', tags: [], fields: [{ name: '08:00', text: 'early' }, { name: '12:00', text: 'later' }] });
  await command('open Sorted');
  await wait(200);
  check(
    'journal: sort="descending" lists the entries from the end of the day, the box still first',
    JSON.stringify($$('#note-view td.interstitial-time:not(.interstitial-now)').map((c) => c.textContent)) === '["12:00","8:00"]' && $('#note-view table.interstitial-log tr:first-child [data-log-note] .cm-content'),
    $('#note-view').innerHTML,
  );
  // disabled, and a day that is not today, show the log without the box; disabled="false" brings the box back
  let tagged = 0; // a note of its own for each, since opening one saves the note on show over it
  const rowsOf = async (tag) => {
    const n = ++tagged;
    M().notes.set(`T${n}`, { id: `T${n}`, title: `Tagged ${n}`, content: tag, content_type: 'text/vnd.rana', tags: [], fields: [{ name: '08:00', text: 'early' }] });
    await command(`open Tagged ${n}`);
    await wait(150);
    return { entries: $$('#note-view td.interstitial-time:not(.interstitial-now)').length, box: Boolean($('#note-view tr.interstitial-entry [data-log-note] .cm-content')) };
  };
  const rules = {};
  for (const tag of ['<interstitial-log/>', '<interstitial-log disabled/>', '<interstitial-log date="2026-11-18"/>', '<interstitial-log date="2026-11-17"/>', '<interstitial-log date="2026-11-17" disabled="false"/>', '<interstitial-log date="2026-11-18" disabled/>']) rules[tag] = await rowsOf(tag);
  const expected = {
    '<interstitial-log/>': true,
    '<interstitial-log disabled/>': false,
    '<interstitial-log date="2026-11-18"/>': true,
    '<interstitial-log date="2026-11-17"/>': false,
    '<interstitial-log date="2026-11-17" disabled="false"/>': true,
    '<interstitial-log date="2026-11-18" disabled/>': false,
  };
  check(
    'journal: the log always shows its entries; the box only when it is not disabled and the day (if one is given) is today, or disabled="false"',
    Object.entries(expected).every(([tag, box]) => rules[tag].entries === 1 && rules[tag].box === box),
    rules,
  );
  for (const n of [...M().notes.values()].filter((n) => /^\d{4}\/\d{2}\/\d{2}$/.test(n.title) || ['Z', 'S'].includes(n.id) || /^T\d$/.test(n.id))) M().notes.delete(n.id);

  // an image note's caption is the alt text (else its title) and its description the aria-label
  M().notes.set('MID', { id: 'MID', title: 'cap.png', media: true, content_type: 'image/png', content: '', tags: [], fields: [{ name: 'caption', text: 'A caption' }, { name: 'description', text: 'A longer description' }] });
  M().notes.set('MID2', { id: 'MID2', title: 'plain.png', media: true, content_type: 'image/png', content: '', tags: [], fields: [] });
  seed('Q', 'Quoted', '<image note="cap.png"/> and <image note="plain.png"/>');
  await command('open Quoted');
  await wait(200);
  const [withCaption, withoutCaption] = $$('#note-view img');
  check(
    'import: alt is the caption, else the title; the caption is the hover tooltip; aria-label is the description',
    withCaption.alt === 'A caption' && withCaption.title === 'A caption' && withCaption.getAttribute('aria-label') === 'A longer description' && !withoutCaption.title && withoutCaption.alt === 'plain.png' && !withoutCaption.hasAttribute('aria-label'),
    $('#note-view').innerHTML,
  );
  M().notes.delete('MID');
  M().notes.delete('MID2');

  // a time of day says whether it is floating or on a zone, and says in red what is not built yet
  M().notes.set('W', {
    id: 'W',
    title: 'When',
    content: 'x',
    content_type: 'text/vnd.rana',
    tags: [],
    fields: [
      { name: 'routine', text: 'T09:00', when: 'floating' },
      { name: 'call', text: '2026-11-17T15:00 ET', when: 'America/New_York' },
      { name: 'day', text: '2026-11-17', when: null },
      { name: 'plain', text: 'hello', when: null },
    ],
  });
  await command('open When');
  await wait(200);
  key(document.body, 'i');
  await wait(150);
  const todo = $$('#note-edit .not-implemented');
  const whens = $$('#note-edit .field-when').map((e) => e.textContent);
  check(
    'time zones: a floating time and a zoned one are labelled, each with red "not implemented" text; a date and plain text are not',
    editing() &&
      JSON.stringify(whens) === '["floating","America/New_York"]' &&
      todo.length === 2 &&
      todo.every((e) => e.textContent.startsWith('not implemented') && getComputedStyle(e).color === 'rgb(255, 0, 0)') &&
      todo[0].textContent.includes('zone button') &&
      /decision required/i.test(todo[1].textContent),
    { whens, todo: todo.map((e) => e.textContent), editing: editing() },
  );
  await escEsc();
  await wait(150);
  M().notes.delete('W');

  // the button over an image of a file: brings it into the vault, and the tag shows the vault's copy
  seed('P', 'Pics', 'see <image path="/pics/pic.png" alt="a pic"/> there');
  await command('open Pics');
  await wait(200);
  const importBox = $('#note-view .importable');
  const keep = importBox && $('button.import-image', importBox);
  check(
    'import: an image of a file has a button in its corner, drawn only on hover',
    keep && $('img', importBox).getAttribute('src') === 'media://localhost/file/' + encodeURIComponent('/pics/pic.png') && keep.querySelector('i.ph-box-arrow-down') && getComputedStyle(keep).position === 'absolute' && getComputedStyle(keep).opacity === '0',
    importBox && importBox.outerHTML,
  );
  keep.click();
  await wait(250);
  const kept = [...M().notes.values()].find((n) => n.media);
  check(
    'import: pressing it makes the image a note, tagged png, with its path, and the tag shows it from there',
    kept && kept.title === 'pic.png' && kept.fields[0].name === 'coqui:captured-path' && kept.fields[0].text === '/pics/pic.png' && JSON.stringify(kept.tags) === '["png"]' && M().notes.get('P').content === 'see <image note="pic.png" alt="a pic"/> there',
    { kept, content: M().notes.get('P').content },
  );
  const afterImg = $('#note-view img');
  check('import: the page now shows the vault copy, with no button', afterImg && afterImg.getAttribute('src') === `media://localhost/note/${kept.id}` && !$('#note-view .importable') && !$('#note-view .note-body button'), $('#note-view').innerHTML);
  check('import: the sidebar lists the new note with an image icon', $$('.notes-list-aside li').some((li) => li.textContent.trim() === 'pic.png' && li.querySelector('.ph-image')), $$('.notes-list-aside li').map((li) => li.outerHTML));
  await command('open pic.png');
  await wait(200);
  check('import: opening the image note shows the picture', $('#note-view img')?.getAttribute('src') === `media://localhost/note/${kept.id}` && title() === 'pic.png', $('#note-view').innerHTML);
  key(document.body, 'i');
  await wait(150);
  check(
    'import: editing an image note offers its title, tags and fields, and no text, type or toolbar',
    editing() && $('#note-edit .cm-editor').offsetParent === null && $('select[name=content_type]').offsetParent === null && document.activeElement === $('input[name=title]') && $('#note-edit').textContent.includes('coqui:captured-path'),
    { editing: editing(), active: document.activeElement && document.activeElement.name },
  );
  const picture = $('#note-edit .media-preview img');
  const fieldsTop = $$('#note-edit input, #note-edit textarea').find((i) => i.value === '/pics/pic.png').getBoundingClientRect().top;
  check(
    'import: editing an image note shows the picture above its fields, with its tag and size fields listed',
    picture && picture.getAttribute('src') === `media://localhost/note/${kept.id}` && picture.getBoundingClientRect().top < fieldsTop && $('#note-edit').textContent.includes('png') && $('#note-edit').textContent.includes('width'),
    { picture: picture && picture.outerHTML, pictureTop: picture && picture.getBoundingClientRect().top, fieldsTop },
  );
  setTitle('Renamed pic');
  key($('input[name=title]'), 'Escape');
  key($('input[name=title]'), 'Escape');
  await wait(250);
  const stillMedia = M().notes.get(kept.id);
  check('import: Esc, Esc saves it and leaves, and it is still an image with no text', !editing() && stillMedia.title === 'Renamed pic' && stillMedia.media && stillMedia.content === '' && stillMedia.content_type === 'image/png', { editing: editing(), stillMedia });
  M().notes.delete(kept.id);
  await command('open Pics');
  await wait(150);

  // Extract: the selection goes to a new note, in a modal, tagged with this note; a transclusion takes its place
  setTitle('Source');
  setDoc('keep this and cut that part, then more');
  editor().dispatch({ selection: { anchor: 14, head: 28 } });
  button('Extract').click();
  await wait(100);
  const exTitle = () => $('dialog input[name=title]');
  check(
    'extract: opens a modal for the new note, no title yet, holding the selection, tagged with the original',
    $('dialog').open && $('dialog h2').textContent === 'EXTRACT-TRANSCLUSION' && exTitle().value === '' && document.activeElement === exTitle() && $('dialog .cm-content').textContent === 'cut that part,' && $('dialog form > div span').textContent === 'Source',
    { open: $('dialog').open, heading: $('dialog h2')?.textContent, text: $('dialog .cm-content')?.textContent, tags: $('dialog form > div span')?.textContent },
  );
  check('extract: nothing is changed in the original yet', editor().state.doc.toString() === 'keep this and cut that part, then more', editor().state.doc.toString());
  $('dialog button[type=submit]').click();
  await wait(100);
  check('extract: no title, no note', $('dialog').open && $('dialog p[role=alert]').textContent !== '' && ![...M().notes.values()].some((n) => n.content === 'cut that part,'), $('dialog p[role=alert]').textContent);
  exTitle().value = 'Cut';
  $('dialog button[type=submit]').click();
  await wait(150);
  const made = [...M().notes.values()].find((n) => n.title === 'Cut');
  check('extract: the new note is saved, with the text and the original as its tag', made && made.content === 'cut that part,' && JSON.stringify(made.tags) === '["Source"]', made);
  check(
    'extract: the text is replaced by a transclusion, with the cursor after it, and the modal is closed',
    !$('dialog').open && editor().state.doc.toString() === 'keep this and <view note="Cut"/> then more' && editor().state.selection.main.head === 14 + '<view note="Cut"/>'.length,
    { doc: editor().state.doc.toString(), open: $('dialog').open },
  );
  setDoc('abc');
  editor().dispatch({ selection: { anchor: 1 } });
  button('Extract').click();
  await wait(50);
  check('extract: nothing selected says so, and opens nothing', !$('dialog').open && $('.modeline-toast')?.textContent === 'Select some text to extract.', $('.modeline-toast')?.textContent);
  setDoc('');
  await escEsc();
  await wait(100);
  await command('close'); // back to a blank note (a note that has a title cannot be blanked)
  await wait(150);

  // the sidebar: a rail with an icon for each panel, Notes first and open; one panel is shown beside it
  const rail = () => $$('aside .rail [data-panel]').map((a) => `${a.dataset.panel}:${a.getAttribute('aria-pressed')}`);
  const pages = () => [!!$('aside .aside-panel .notes-list-aside'), !!$('aside .aside-panel div.file-explorer')];
  const railOf = (open) => JSON.stringify(['notes', 'chats', 'library', 'files', 'calendar', 'repl', 'chromium', 'settings'].map((p) => `sidebar.${p}:${p === open}`));
  check('aside: the rail has every panel, Notes first and open, its panel shown', JSON.stringify(rail()) === railOf('notes') && JSON.stringify(pages()) === '[true,false]', { rail: rail(), pages: pages() });

  // Settings: the gear at the foot of the rail. The sidebar is a menu of pages, and the page picked is where the note was
  {
    check('settings: the gear is at the foot of the rail, above the fold control', !!$('aside .rail .rail-foot [data-panel="sidebar.settings"] .ph-gear-six') && !!$('aside .rail .rail-foot [data-fold]'));
    panel('settings');
    await wait(200);
    const menuItems = () => $$('aside .settings-menu [data-settings-page]').map((b) => b.dataset.settingsPage);
    const shown = () => $('#stage-view:not([hidden]) .settings-page')?.dataset.settingsPage;
    const go = async (page) => {
      $(`aside .settings-menu [data-settings-page="${page}"]`).click();
      await wait(200);
    };
    const pick = () => $('#stage-view .settings-page select[data-setting="theme"]');
    check(
      'settings: the gear opens a menu of pages in the sidebar, and a page of it where the note was',
      JSON.stringify(rail()) === railOf('settings') && JSON.stringify(menuItems()) === JSON.stringify(['theme', 'palette', 'fonts', 'sidebar', 'new-chats', 'models', 'opening', 'performance']) &&
        !!shown() && $('#note-view').hidden && $('aside .settings-menu [aria-current="page"]')?.dataset.settingsPage === shown(),
      { rail: rail(), menu: menuItems(), shown: shown() },
    );
    await go('theme');
    check('settings: Theme shows the theme picked', shown() === 'theme' && pick()?.value === 'folio');
    check('settings: Theme, Palette and Fonts show a piece of a note beside their controls', !!$('#stage-view .settings-page .settings-preview h1'));
    const accent = () => document.documentElement.style.getPropertyValue('--accent');
    pick().value = 'nord';
    pick().dispatchEvent(new Event('change'));
    await wait(200);
    const kept = M().notes.get('builtin:settings');
    const field = (name) => kept?.fields.find((f) => f.name === name)?.text;
    check('settings: a theme picked puts its colors on the settings note and on the page; its fonts follow it, unwritten', field('theme') === 'nord' && field('color.accent') === '#88c0d0' && !field('font.mono.family') && accent() === '#88c0d0' && document.documentElement.dataset.scheme === 'dark', { fields: kept?.fields?.slice(0, 5), accent: accent() });
    await go('palette');
    check('settings: a page picked in the menu is shown, and marked', shown() === 'palette' && $('aside .settings-menu [aria-current="page"]')?.dataset.settingsPage === 'palette' && !!$('#stage-view .settings-preview'));
    const swatch = $('#stage-view input[type=color][data-color="accent"]');
    swatch.value = '#ff0000';
    swatch.dispatchEvent(new Event('change'));
    await wait(150);
    check('settings: one color changed is that color only', M().notes.get('builtin:settings').fields.find((f) => f.name === 'color.accent')?.text === '#ff0000' && accent() === '#ff0000' && field('color.bg-surface') === '#2e3440');
    await go('fonts');
    check('settings: Fonts has the three fonts', JSON.stringify($$('#stage-view .settings-section h3').map((h) => h.textContent)) === '["Interface","Reading","Code"]');
    await go('sidebar');
    check('settings: Sidebar has the icon size, and the aurora of a dark theme', !!$('#stage-view input[data-setting="ui.sidebar-icon-size"]') && !!$('#stage-view input[data-setting="ui.aurora"]'));
    panel('notes');
    await wait(150);
    check('settings: leaving Settings gives the note its place back, and the settings note is not in the Notes panel', !$('#note-view').hidden && !$('#stage-view .settings-page') && !$$('aside .notes-panel a[data-id]').some((a) => a.dataset.id === 'builtin:settings'));
    panel('settings');
    await wait(200);
    check('settings: Settings opens again on the page last shown', shown() === 'sidebar');
    // back to the default, for the checks after
    await go('theme');
    pick().value = 'folio';
    pick().dispatchEvent(new Event('change'));
    await wait(150);

    // Chat: what new chats start with, and each model, as the fields the app reads off their notes
    const f = (name, text) => ({ name, text });
    M().notes.set('builtin:template-chat', { id: 'builtin:template-chat', title: '@:/template/chat', content: '', content_type: 'vnd.note-template', tags: [], revision: 0, fields: [f('model', ''), f('system-prompt', 'Be brief.'), f('thinking', 'on'), f('context-window', ''), f('max-tokens', '')] });
    M().notes.set('model-g', { id: 'model-g', title: 'Gemma', content: '', content_type: 'text/x-rana', tags: [], revision: 0, fields: [f('model-file', 'gemma.gguf'), f('path', '/m/gemma.gguf'), f('capabilities', 'chat vision'), f('quantization', 'Q4_K_M'), f('file-size', '5000000000'), f('temperature', '0.7'), f('lazy-load', 'true')] });
    M().notes.set('model-e', { id: 'model-e', title: 'Embedder', content: '', content_type: 'text/x-rana', tags: [], revision: 0, fields: [f('model-file', 'e.gguf'), f('path', '/m/gone/e.gguf'), f('capabilities', 'embed')] });
    panel('notes');
    await wait(150);
    check("models: a model's note is not in the Notes panel", !$$('aside .notes-panel a[data-id]').some((a) => a.dataset.id.startsWith('model-')));
    panel('settings');
    await wait(200);
    check('models: each model is a page under Models in the menu, with its state', JSON.stringify(menuItems().slice(-2)) === '["model:model-e","model:model-g"]' && $('aside .settings-menu [data-settings-page="model:model-e"]').textContent.includes('file missing'), menuItems());
    await go('models');
    const item = (id) => $(`#stage-view .settings-model-item[data-model="${id}"]`);
    check('models: Models lists each model with its state', !!item('model-g') && item('model-g').textContent.includes('unloaded') && item('model-e').textContent.includes('file missing'));
    await go('new-chats');
    const defaults = $('#stage-view select[data-field="model"]');
    check('models: only a model that answers can start new chats', JSON.stringify([...(defaults?.options || [])].map((o) => o.value)) === JSON.stringify(['', 'Gemma']));
    defaults.value = 'Gemma';
    defaults.dispatchEvent(new Event('change'));
    await wait(120);
    const chatField = (name) => M().notes.get('builtin:template-chat').fields.find((x) => x.name === name)?.text;
    check("models: picking a model for new chats sets the chat defaults' model", chatField('model') === 'Gemma');
    await go('models');
    item('model-g').click();
    await wait(200);
    check('models: a model in the list opens its page', shown() === 'model:model-g' && $('#stage-view .settings-page-title')?.textContent === 'Gemma');
    const temp = $('#stage-view input[data-field="temperature"]');
    temp.value = '0.4';
    temp.dispatchEvent(new Event('change'));
    await wait(120);
    const modelField = (id, name) => M().notes.get(id).fields.find((x) => x.name === name)?.text;
    check("models: a setting changed is that field of the model's note", !!temp && modelField('model-g', 'temperature') === '0.4' && modelField('model-g', 'quantization') === 'Q4_K_M');
    check(
      'models: no field the app does not read is offered, nor a way to open the note',
      !$('#stage-view input[data-field="quantization"], #stage-view input[data-field="model-file"]') && !/open as note/i.test($('#stage-view .settings-page').textContent),
    );
    const load = $$('#stage-view .settings-model-actions button').find((b) => b.textContent === 'Load');
    load?.click();
    await wait(200);
    check('models: Load loads it, and its page says so', !!load && shown() === 'model:model-g' && $$('#stage-view .settings-model-actions button').some((b) => b.textContent === 'Unload') && $('aside .settings-menu [data-settings-page="model:model-g"]').textContent.includes('loaded'));
    await go('model:model-e');
    check('models: one whose file is missing cannot be loaded', !$$('#stage-view .settings-model-actions button').some((b) => b.textContent === 'Load'));
    // as they were, for the checks after
    for (const id of ['model-g', 'model-e', 'builtin:template-chat']) M().notes.delete(id);
    M().models = {};
    await go('theme');
    panel('notes');
    await wait(100);
  }
  panel('files');
  await wait(80);
  check('aside: Files shows its own panel in place of Notes', JSON.stringify(rail()) === railOf('files') && JSON.stringify(pages()) === '[false,true]', { rail: rail(), pages: pages() });
  // the top of the list: `.` and `..`; `..` makes the folder above the top, until there is none
  const fileRow = (name) => $$('.file-explorer li > span').find((r) => r.textContent.trim() === name);
  const rows = () => $$('.file-explorer > ul > li > span').map((r) => r.textContent.trim());
  const listed = (dots) => JSON.stringify(rows()) === JSON.stringify([...dots, 'src', 'a.txt', 'Pic.PNG', 'Read.md']);
  check('files: the list starts with . and .., then the folders and files', listed(['.', '..']), rows());
  fileRow('..').click();
  await wait(80);
  check('files: .. makes the folder above the top, and at the top of the disk there is no ..', listed(['.']) && fileRow('.').title === '/', { rows: rows(), title: fileRow('.').title });
  fileRow('.').click();
  await wait(80);
  check('files: . reads the folder again', listed(['.']), rows());
  const esc = () => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  // clicking a file: a text file does nothing; an image is put on the stage, in the place of the note
  fileRow('a.txt').click();
  await wait(50);
  check('files: a text file opens nothing', $('#stage-view').hidden, null);
  fileRow('Pic.PNG').click();
  await wait(100);
  const shown = $('#stage-view img');
  check(
    'files: an image opens on the stage, from the media scheme, with no import button',
    !$('#stage-view').hidden && shown && shown.getAttribute('src') === 'media://localhost/file/' + encodeURIComponent('/Pic.PNG') /* the top is now / */ && !$('#stage-view .importable'),
    shown && shown.outerHTML,
  );
  esc();
  await wait(50);
  check('files: Esc lets the stage go', $('#stage-view').hidden, null);
  // the calendar: its icon on the rail puts a calendar in the main page; the tab changes the list and not the page; a row
  // says what the date in focus becomes, and the panel and the page are drawn around it
  panel('calendar');
  await wait(120);
  const calPage = () => $('#stage-view .calendar-main');
  check('calendar: its icon opens its panel and puts a calendar in the main page, in place of the note', !!$('aside .calendar-panel') && !!calPage() && !$('#stage-view').hidden && $('#note-view').hidden, { panel: !!$('aside .calendar-panel'), page: !!calPage() });
  check('calendar: it opens on the month, looking at today', calPage()?.dataset.calUnit === 'month' && calPage()?.dataset.focusSeen === '', calPage()?.outerHTML);
  const tab = (u) => $(`aside [data-cal-tab="sidebar.calendar.${u}"]`);
  const shownTabs = () => $$('aside [data-cal-tab-panel]').filter((p) => !p.hidden).map((p) => p.dataset.calTabPanel);
  tab('week').click();
  await wait(60);
  check('calendar: a tab changes the list and leaves the main page as it was', JSON.stringify(shownTabs()) === '["sidebar.calendar.week"]' && calPage()?.dataset.calUnit === 'month', { shown: shownTabs(), unit: calPage()?.dataset.calUnit });
  $('aside [data-cal-tab-panel="sidebar.calendar.week"] [data-cal-view]').click();
  await wait(120);
  check(
    'calendar: a row sets the focus and the main page shows it as that view; the panel is drawn around it, on the same tab',
    calPage()?.dataset.calUnit === 'week' && calPage()?.dataset.focusSeen === '2026-03-01' && $('aside .calendar-panel')?.dataset.focusSeen === '2026-03-01' && JSON.stringify(shownTabs()) === '["sidebar.calendar.week"]',
    { unit: calPage()?.dataset.calUnit, page: calPage()?.dataset.focusSeen, panel: $('aside .calendar-panel')?.dataset.focusSeen, shown: shownTabs() },
  );
  $('#stage-view [data-cal-view]').click();
  await wait(120);
  check('calendar: a button in the main page moves the focus, and the panel follows', calPage()?.dataset.focusSeen === '2026-05-01' && $('aside .calendar-panel')?.dataset.focusSeen === '2026-05-01', { page: calPage()?.dataset.focusSeen, panel: $('aside .calendar-panel')?.dataset.focusSeen });
  // an empty place in it is where an event is made: a day of a month, or an hour of a column of hours
  $('#stage-view td.cal-day').click();
  await wait(150);
  check('calendar: pressing a day opens the form for an event on it', $('dialog').open && $('dialog h3')?.textContent === 'New Event — 2026-05-02', $('dialog h3')?.textContent);
  // its time is a picker: a date, with the box for a whole day ticked; unticked it is a date and an hour and minute
  const when = () => $('dialog .cal-create-when input:not([type="checkbox"])');
  const allDayBox = () => $('dialog .cal-create-when input[type="checkbox"]');
  const pickers = () => $$('dialog .cal-create-when input:not([type="checkbox"])').map((i) => `${i.type}:${i.value}`);
  check('calendar: every time field of the form is a picker (when it begins, when it ends, until), and a day is all day', JSON.stringify(pickers()) === '["date:2026-05-02","date:","date:"]' && allDayBox().checked, pickers());
  allDayBox().click();
  check('calendar: unticking all day makes it a date and time picker, at nine in the morning', when().type === 'datetime-local' && when().value === '2026-05-02T09:00', { type: when().type, value: when().value });
  allDayBox().click();
  check('calendar: and ticking it again drops the hour', when().type === 'date' && when().value === '2026-05-02', { type: when().type, value: when().value });
  $('dialog input[required]').value = 'Dentist';
  M().calls.length = 0;
  $('dialog form').requestSubmit();
  await wait(200);
  const saved = M().calls.find((c) => c[0] === 'save_note')?.[1]?.note;
  check('calendar: and making it saves a note scheduled that day, and the page is drawn again', !$('dialog').open && saved?.title === 'Dentist' && saved.fields.some((f) => f.name === 'scheduled' && f.text === '2026-05-02') && M().calls.some((c) => c[0] === 'draw_component'), { saved, calls: M().calls.map((c) => c[0]) });
  const track = $('#stage-view .cal-track').getBoundingClientRect();
  $('#stage-view .cal-track').dispatchEvent(new MouseEvent('click', { bubbles: true, clientY: track.top + track.height / 2 }));
  await wait(150);
  check('calendar: pressing the middle of a column of hours is the hour, 12', $('dialog').open && $('dialog h3')?.textContent === 'New Event — 2026-05-03 12:00', $('dialog h3')?.textContent);
  check('calendar: an hour of a column is an hour long to begin with: it begins at 12:00 and ends at 13:00', JSON.stringify(pickers().slice(0, 2)) === '["datetime-local:2026-05-03T12:00","datetime-local:2026-05-03T13:00"]', pickers());
  // moving when it begins moves when it ends, so it is as long as it was
  const begins = when();
  begins.value = '2026-05-03T15:30';
  begins.dispatchEvent(new Event('input', { bubbles: true }));
  check('calendar: moving when it begins moves when it ends with it', JSON.stringify(pickers().slice(0, 2)) === '["datetime-local:2026-05-03T15:30","datetime-local:2026-05-03T16:30"]', pickers());
  // a field added as a date and time is a picker too
  const addKind = $('dialog .cal-create-field-add select');
  addKind.value = 'when';
  addKind.dispatchEvent(new Event('change', { bubbles: true }));
  $('dialog .cal-create-field-add input[placeholder="field (e.g. provider)"]').value = 'reminder';
  $('dialog .cal-create-field-add input[type="datetime-local"]').value = '2026-05-03T08:00';
  $$('dialog button').find((b) => b.textContent === '+ ADD').click();
  check('calendar: a field added as a date and time is a picker too', pickers().includes('datetime-local:2026-05-03T08:00') && pickers().length === 4, pickers());
  $$('dialog button').find((b) => b.textContent === 'Cancel')?.click();
  await wait(60);
  panel('files');
  await wait(120);
  check('calendar: leaving its panel gives the main page back', $('#stage-view').hidden === true || !calPage(), { hidden: $('#stage-view').hidden, page: !!calPage() });
  // a Markdown file opens on the stage; the rest of a long one is read as it is scrolled to, and let go on Esc
  const tall = (n) => `<h1>Part ${n}</h1><p style="height:6000px">text ${n}</p>`;
  // a link in it opens in the browser, and the window itself never follows it (the click is cancelled)
  window.__mock.markdown = { '/Read.md': { pieces: ['<p><a href="https://example.org/x">web</a></p>', '<p>more</p>'] } };
  fileRow('Read.md').click();
  await wait(150);
  M().calls.length = 0;
  const webLink = new MouseEvent('click', { bubbles: true, cancelable: true });
  $('#stage-view .viewed a').dispatchEvent(webLink);
  const middle = new MouseEvent('auxclick', { bubbles: true, cancelable: true, button: 1 });
  $('#stage-view .viewed a').dispatchEvent(middle);
  await wait(50);
  check(
    'markdown: a web link asks the backend to open the browser, and the click and middle click are both cancelled',
    webLink.defaultPrevented && middle.defaultPrevented && JSON.stringify(M().calls.filter((c) => c[0] === 'open_external')) === '[["open_external",{"url":"https://example.org/x"}]]',
    M().calls.map((c) => c[0]),
  );
  esc();
  await wait(50);
  // a selection in it gets an icon at its end; the icon opens a form with an empty title and the quote, quoted as a note
  window.__mock.markdown = { '/Read.md': { pieces: ['<h2>Spike</h2><ol><li>Speed on a load.</li><li>Is it <b>bounded</b> &lt;b&gt;?</li></ol><p>after</p>'] } };
  fileRow('Read.md').click();
  await wait(150);
  check('annotate: with nothing selected there is no icon', $('#stage-view .annotate-icon')?.hidden === true, $('#stage-view .annotate-icon')?.outerHTML);
  getSelection().setBaseAndExtent($('#stage-view .viewed h2').firstChild, 0, $('#stage-view .viewed ol li:last-child'), 3);
  await wait(300);
  const quoteIcon = $('#stage-view .annotate-icon');
  const iconBox = quoteIcon.getBoundingClientRect();
  const lastLine = $('#stage-view .viewed ol li:last-child').getBoundingClientRect();
  check(
    'annotate: selecting text shows the quotes icon at the end of the selection',
    !quoteIcon.hidden && quoteIcon.querySelector('i.ph-quotes') && iconBox.left >= lastLine.left && iconBox.top >= lastLine.top - 4 && iconBox.top <= lastLine.bottom + 4,
    { hidden: quoteIcon.hidden, iconBox: [iconBox.left, iconBox.top], lastLine: [lastLine.left, lastLine.top, lastLine.bottom] },
  );
  quoteIcon.click();
  await wait(100);
  const quote = $('#stage-view .annotate-form .cm-content').innerText;
  check(
    'annotate: the icon opens a form with the title empty and focused, the folder of the file, and the selection quoted',
    $('#stage-view .annotate-form') && $('#stage-view .annotate-form input[name=title]').value === '' && document.activeElement === $('#stage-view .annotate-form input[name=title]') && $('#stage-view .annotate-path').textContent === 'Path: /' && /^> Spike/m.test(quote) && quote.includes('> Is it bounded &lt;b>?') && !quote.includes('<b>'),
    quote,
  );
  key($('#stage-view .annotate-form input[name=title]'), 'Tab');
  await wait(50);
  const annotated = $('#stage-view .annotate-form .cm-editor');
  check('annotate: Tab goes to the end of the quote, ready to write under it', annotated.contains(document.activeElement) && EditorView.findFromDOM(annotated).state.selection.main.head === EditorView.findFromDOM(annotated).state.doc.length, document.activeElement.className);
  const saveButton = [...$$('#stage-view .annotate-form button')].find((b) => b.textContent === 'Save');
  saveButton.click();
  await wait(50);
  check('annotate: Save without a title says so and keeps the form', $('#stage-view .annotate-form') && $('#stage-view .annotate-form p[role=alert]').textContent !== '', $('#stage-view .annotate-form p[role=alert]')?.textContent);
  const titleBox = $('#stage-view .annotate-form input[name=title]');
  titleBox.value = 'My thoughts';
  saveButton.click();
  await wait(100);
  const quoted = [...M().notes.values()].find((n) => n.title === 'My thoughts');
  check(
    'annotate: Save makes the note: tagged with the file, its path in coqui:captured-path, the quote as the text; the stage stays on the file',
    quoted && JSON.stringify(quoted.tags) === '["Read.md"]' && quoted.fields[0].name === 'coqui:captured-path' && quoted.fields[0].text === '/Read.md' && quoted.content.startsWith('> Spike') && !$('#stage-view .annotate-form') && !$('#stage-view').hidden,
    quoted,
  );
  // Esc closes the form and not the window
  getSelection().setBaseAndExtent($('#stage-view .viewed p').firstChild, 0, $('#stage-view .viewed p').firstChild, 3);
  await wait(300);
  $('#stage-view .annotate-icon').click();
  await wait(50);
  $('#stage-view .annotate-form input[name=title]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await wait(50);
  check('annotate: Esc closes the form and leaves the stage on the file', !$('#stage-view .annotate-form') && !$('#stage-view').hidden, null);
  // a file with a reference: the form shows its entry in BibTeX's terms, laid out by type, and Save sends it back
  window.__mock.citations = {
    '/Read.md': { title: 'spike2024', created: false, entry_type: 'book', fields: { title: 'Spike', author: 'Doe, Jane', year: '2024' }, types: ['article', 'book'], orders: { article: ['author', 'title', 'journal', 'year'], book: ['author', 'title', 'publisher', 'year'] } },
  };
  getSelection().setBaseAndExtent($('#stage-view .viewed p').firstChild, 0, $('#stage-view .viewed p').firstChild, 3);
  await wait(300);
  $('#stage-view .annotate-icon').click();
  await wait(100);
  const citeForm = $('#stage-view .annotate-citation');
  const citeRows = () => [...citeForm.querySelectorAll('input')].map((i) => i.name);
  check(
    'citation: the form shows the reference, its type selected and the fields that type asks for, in order',
    citeForm && citeForm.querySelector('summary').textContent === 'Citation: spike2024' && citeForm.querySelector('select[name=entrytype]').value === 'book' && JSON.stringify(citeRows()) === '["author","title","publisher","year"]' && citeForm.querySelector('input[name=author]').value === 'Doe, Jane',
    citeForm?.outerHTML,
  );
  const typeIn = (name, value) => {
    const input = citeForm.querySelector(`input[name=${name}]`);
    input.value = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
  };
  typeIn('publisher', 'Acme');
  const entryType = citeForm.querySelector('select[name=entrytype]');
  entryType.value = 'article';
  entryType.dispatchEvent(new Event('change', { bubbles: true }));
  check(
    "citation: a change of type lays out that type's fields and keeps what was typed",
    JSON.stringify(citeRows()) === '["author","title","journal","year","publisher"]' && citeForm.querySelector('input[name=publisher]').value === 'Acme',
    citeRows(),
  );
  typeIn('journal', 'JAIR');
  M().calls.length = 0;
  $('#stage-view .annotate-form input[name=title]').value ||= 'Spike notes';
  [...$$('#stage-view .annotate-form button')].find((b) => b.textContent === 'Save').click();
  await wait(100);
  const sent = M().calls.find((c) => c[0] === 'update_citation_fields')?.[1];
  check(
    'citation: Save sends the reference its type and fields by their BibTeX names',
    sent && sent.title === 'spike2024' && sent.entryType === 'article' && sent.fields.journal === 'JAIR' && sent.fields.publisher === 'Acme' && sent.fields.author === 'Doe, Jane' && !$('#stage-view .annotate-form'),
    sent,
  );
  for (const n of [...M().notes.values()].filter((n) => n.title === 'Spike notes')) M().notes.delete(n.id);
  window.__mock.citations = {};
  getSelection().removeAllRanges();
  document.activeElement?.blur();
  await wait(50);
  esc();
  await wait(50);
  M().notes.delete(quoted.id);
  window.__mock.markdown = { '/Read.md': { pieces: [tall(1), tall(2), '<p>The end</p>'] } };
  M().closed = [];
  M().calls.length = 0; // a slow page may have asked for the last file's second piece only now
  fileRow('Read.md').click();
  await wait(150);
  const viewing = () => $('#stage-view .viewed');
  check(
    'markdown: it opens on the stage with only its first piece, and more is not asked for yet',
    !$('#stage-view').hidden && $('#stage-view .stage-head h4').textContent === 'Read.md' && viewing().textContent.includes('Part 1') && !viewing().textContent.includes('Part 2') && !M().calls.some((c) => c[0] === 'view_more'),
    { open: !$('#stage-view').hidden, text: viewing()?.textContent.slice(0, 40), calls: M().calls.map((c) => c[0]).slice(-4) },
  );
  const trace = [];
  $('#stage-view').scrollTop = $('#stage-view').scrollHeight;
  for (let i = 0; i < 6; i++) {
    await wait(50);
    trace.push([M().calls.filter((c) => c[0] === 'view_more').length, $('#stage-view').scrollTop, $('#stage-view').scrollHeight]);
  }
  check('markdown: scrolling to the end of it brings the next piece after it, and keeps the first', viewing().textContent.includes('Part 1') && viewing().textContent.includes('Part 2') && !viewing().textContent.includes('The end'), { trace, text: viewing().textContent.slice(0, 80), top: $('#stage-view').scrollTop, scrollHeight: $('#stage-view').scrollHeight, client: $('#stage-view').clientHeight, overflow: getComputedStyle($('#stage-view')).overflow, calls: M().calls.map((c) => c[0]).slice(-3) });
  $('#stage-view').scrollTop = $('#stage-view').scrollHeight;
  await wait(300);
  check('markdown: the last piece ends the reading, and no more is asked for', viewing().textContent.includes('The end') && !$('#stage-view .view-end') && M().calls.filter((c) => c[0] === 'view_more').length === 2, M().calls.filter((c) => c[0] === 'view_more').length);
  esc();
  await wait(100);
  check('markdown: Esc lets the file go, and the note is back', $('#stage-view').hidden && !$('#note-view').hidden && JSON.stringify(M().closed) === '["/Read.md"]', M().closed);
  // a short one has no more to read
  {
    const rust = '// hi\nfn main() {\n    let s = "a &lt; b";\n}\n';
    window.__mock.markdown = { '/Read.md': { pieces: [`<pre><code class="language-rust">${rust}</code></pre><pre><code class="language-klingon">fn x</code></pre><pre><code>fn y</code></pre>`] } };
    fileRow('Read.md').click();
    await wait(150);
    const codes = () => [...viewing().querySelectorAll('code')];
    for (let i = 0; i < 40 && !codes()[0]?.childElementCount; i += 1) await wait(50);
    const ink = (word) => {
      const span = [...codes()[0].querySelectorAll('span')].find((e) => e.textContent === word);
      return span && getComputedStyle(span).color;
    };
    const plain = getComputedStyle(codes()[0]).color;
    check('code: a language that is known is coloured, with its text as it was', new Set([plain, ink('fn'), ink('"a < b"'), ink('// hi')]).size === 4 && ink('fn') && codes()[0].textContent === '// hi\nfn main() {\n    let s = "a < b";\n}\n', codes()[0]?.outerHTML);
    check('code: one that is not known, or not named, is left as it is', codes().length === 3 && !codes()[1].childElementCount && !codes()[2].childElementCount, null);
    esc();
    await wait(100);
  }
  window.__mock.markdown = { '/Read.md': { pieces: ['<p>Short</p>'] } };
  M().calls.length = 0;
  fileRow('Read.md').click();
  await wait(150);
  check('markdown: a short file is one piece with nothing to read on', !$('#stage-view').hidden && !$('#stage-view .view-end') && viewing().textContent === 'Short', null);
  window.__mock.markdown = { '/Read.md': { pieces: [tall(1), tall(2)] } };
  M().closed = [];
  // switching to the Notes panel gives the stage up too
  fileRow('Read.md').click();
  await wait(150);
  panel('notes');
  await wait(50);
  check('stage: the Notes panel lets the stage go, with the note back in its place', $('#stage-view').hidden && !$('#note-view').hidden && JSON.stringify(M().closed) === '["/Read.md"]', M().closed);
  panel('files');
  await wait(50);
  fileRow('Read.md').click();
  await wait(150);
  fileRow('Read.md').click();
  await wait(150);
  check('stage: another file replaces what is on it', !$('#stage-view').hidden && $$('#stage-view .stage-head h4').length === 1, null);
  esc();
  await wait(50);
  // the button in the upper right of the stage keeps the file in the vault, and shows the note it made
  window.__mock.markdown = { '/Read.md': { pieces: ['<p>Not for keeping</p>'], importable: false } };
  fileRow('Read.md').click();
  await wait(150);
  check('import: a file that cannot be kept has no button', !$('#stage-view').hidden && !$('#stage-view .stage-import'), null);
  esc();
  await wait(50);
  fileRow('Pic.PNG').click();
  await wait(150);
  const keepButton = $('#stage-view .stage-import');
  const [headBox, buttonBox] = [$('#stage-view .stage-head').getBoundingClientRect(), keepButton?.getBoundingClientRect()];
  check('import: an image on the stage has the button in the upper right corner', keepButton && buttonBox.right > headBox.right - 40 && buttonBox.top < headBox.top + 40, { headBox, buttonBox });
  keepButton.click();
  await wait(150);
  const keptImage = [...M().notes.values()].find((n) => n.title === 'Pic.PNG');
  check(
    'import: pressing it makes the note, with the path it came from, and shows that note in place of the stage',
    keptImage && keptImage.fields[0].name === 'coqui:captured-path' && keptImage.fields[0].text === '/Pic.PNG' && $('#stage-view').hidden && !$('#note-view').hidden && $('#note-view img'),
    { keptImage, stage: $('#stage-view').hidden, view: $('#note-view').innerHTML.slice(0, 120) },
  );
  M().notes.delete(keptImage.id);
  window.__mock.markdown = { '/Read.md': { pieces: ['<p>Read this</p>'] } };
  panel('files');
  await wait(50);
  fileRow('Read.md').click();
  await wait(150);
  $('#stage-view .stage-import').click();
  await wait(150);
  const text = [...M().notes.values()].find((n) => n.title === 'Read.md');
  check(
    'import: a Markdown file becomes a Markdown note holding its text, and is shown',
    text && text.content_type === 'text/markdown' && text.content.includes('imported text') && $('#stage-view').hidden && !$('#note-view').hidden,
    text,
  );
  // a file already kept says so in the corner, and the button opens that note instead of making another
  panel('files');
  await wait(50);
  const before = M().notes.size;
  fileRow('Read.md').click();
  await wait(150);
  const marker = $('#stage-view .stage-kept');
  check('import: a file already kept shows the marker, and no button to keep it again', marker && marker.title.includes('Read.md') && !$('#stage-view .stage-import:not(.stage-kept)') && !$('#stage-view .stage-hint'), $('#stage-view .stage-head')?.innerHTML);
  marker.click();
  await wait(150);
  check('import: the marker opens the note it was kept as, and makes no other', $('#stage-view').hidden && !$('#note-view').hidden && title() === 'Read.md' && M().notes.size === before, { title: title(), size: M().notes.size, before });
  // the file changed since: it can be kept again, as a new note, and the corner says what it was kept as before
  window.__mock.changed = ['/Read.md'];
  panel('files');
  await wait(50);
  fileRow('Read.md').click();
  await wait(150);
  check('import: a changed file has the button again, with a hint naming the earlier note', !$('#stage-view .stage-kept') && $('#stage-view button.stage-import') && $('#stage-view .stage-hint')?.textContent.includes('Read.md'), $('#stage-view .stage-head')?.innerHTML);
  $('#stage-view button.stage-import').click();
  await wait(150);
  check('import: pressing it makes a note of its own', title() === 'Read.md (2)' && M().notes.size === before + 1, { title: title(), size: M().notes.size });
  window.__mock.changed = [];
  for (const n of [...M().notes.values()].filter((n) => n.fromFile)) M().notes.delete(n.id);

  panel('notes');
  await wait(50);
  check('aside: Notes again', JSON.stringify(pages()) === '[true,false]', pages());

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
  check('B-012 the page shows the note asked for last', title() === 'Bbb' && $('#note-view .note-body').textContent === 'BBBB fast', { title: title(), view: view() });
  const order = calls('open_note', 'render');
  check(
    'B-013 two opens at once run one after the other',
    JSON.stringify(order) === JSON.stringify(['open_note:Aaa', 'render', 'open_note:Bbb', 'render']),
    order,
  );

  // the Notes page: the whole list is in `.notes-list-aside`, each item has the note icon before its name,
  // there are no bullets and no indent, and the other notes are still links
  const box = $('aside .aside-panel .notes-list-aside');
  const list = box && $('ul', box);
  check(
    'aside: the list is inside .notes-list-aside, with an icon on each item',
    box && box.children.length === 1 && list === box.firstElementChild && $$('li', box).length >= 2 && $$('li', box).every((li) => li.firstElementChild?.matches('.ph.ph-note')),
    { html: box && box.outerHTML.slice(0, 300) },
  );
  check(
    'aside: no bullets, no indent, and the other notes are still links',
    list && getComputedStyle(list).listStyleType === 'none' && getComputedStyle(list).paddingLeft === '0px' && $$('a[data-id][href="#"]', box).length >= 1,
    { type: list && getComputedStyle(list).listStyleType, padding: list && getComputedStyle(list).paddingLeft, links: box && $$('a[data-id]', box).length },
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

  // B-014: a failing sidebar refresh says so
  M().fail = { draw_component: 'the database is on fire' };
  await emit('new-note');
  await wait(300);
  check('B-014 a real error is shown', message() === 'the database is on fire', message());
  M().fail = {};
  // (with no vault open the window is the full-screen error instead: see the checks at the end)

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

  // undo and redo stay within the note they were made in: another note's text is never a step away
  seed('UA', 'Undo A', 'the text of A');
  seed('UB', 'Undo B', 'the text of B');
  const steps = (f) => {
    let n = 0;
    while (n < 50 && f({ state: editor().state, dispatch: (tr) => editor().dispatch(tr) })) n += 1;
    return n;
  };
  await command('open Undo A');
  await wait(300);
  key(document.body, 'i');
  await wait(300);
  editor().dispatch({ changes: { from: 0, insert: 'typed in A, ' } });
  await escEsc();
  await command('open Undo B');
  await wait(300);
  key(document.body, 'i');
  await wait(300);
  check('undo: a note just opened has nothing to undo or redo', steps(undo) === 0 && steps(redo) === 0 && editor().state.doc.toString() === 'the text of B', editor().state.doc.toString());
  editor().dispatch({ changes: { from: 0, insert: 'typed in B, ' } });
  const undone = steps(undo);
  check('undo: it goes back to the text the note was opened with, and no further', undone === 1 && editor().state.doc.toString() === 'the text of B', { undone, doc: editor().state.doc.toString() });
  steps(redo);
  check('undo: and redo brings the typing back', editor().state.doc.toString() === 'typed in B, the text of B', editor().state.doc.toString());
  steps(undo);
  await escEsc();
  await wait(200);
  check('undo: what is saved is each note\'s own text', M().notes.get('UB').content === 'the text of B' && M().notes.get('UA').content === 'typed in A, the text of A', { a: M().notes.get('UA').content, b: M().notes.get('UB').content });
  key(document.body, 'i');
  await wait(300);
  const modeSaid = () => $('.modeline-left').textContent;
  const inserting = modeSaid();
  Vim.handleKey(getCM(editor()), '<Esc>', 'mapping');
  await wait(50);
  check('undo: the Vim mode is still followed after notes are opened', inserting.includes('INSERT') && modeSaid().includes('NORMAL'), [inserting, modeSaid()]);
  await escEsc();
  await wait(200);

  // a note is saved only when it was changed, and never over a change made elsewhere since it was read
  seed('SA', 'Save A', 'first');
  const stored = () => M().notes.get('SA');
  const elsewhere = (change) => M().notes.set('SA', { ...stored(), ...change, revision: (stored().revision ?? 1) + 1 });
  const savesOf = (id) => M().calls.filter(([c, a]) => c === 'save_note' && a.note.id === id).length;
  await command('open Save A');
  await wait(300);
  elsewhere({ content: 'from a feed' });
  await command('open Undo A');
  await wait(300);
  check('save: a note only looked at is not saved on leaving it', savesOf('SA') === 0 && stored().content === 'from a feed', stored());
  await command('open Save A');
  await wait(300);
  key(document.body, 'i');
  await wait(300);
  setDoc('mine');
  elsewhere({ tags: ['new'] });
  await escEsc();
  await wait(300);
  check('save: a change here and another elsewhere are both kept', stored().content === 'mine' && stored().tags.join() === 'new' && !editing(), stored());
  const clashing = async (theirs) => {
    key(document.body, 'i');
    await wait(300);
    setDoc('mine again');
    elsewhere({ content: theirs });
    await escEsc();
    await wait(300);
  };
  await clashing('theirs');
  check('save: the same part changed on both sides is asked about', $('dialog').open && stored().content === 'theirs', stored());
  button('Keep both').click();
  await wait(400);
  check('save: Keep both leaves theirs and makes a note of mine', stored().content === 'theirs' && byTitleIn('Save A/mine')?.content === 'mine again' && !$('dialog').open && view().includes('theirs'), { stored: stored(), mine: byTitleIn('Save A/mine'), view: view() });
  await clashing('theirs too');
  button('Cancel').click();
  await wait(300);
  check('save: Cancel saves nothing and loses nothing', stored().content === 'theirs too' && editing() && editor().state.doc.toString() === 'mine again', { stored: stored(), editing: editing() });
  await escEsc();
  // the dialog asks again; a closed one still holds its buttons, so wait for it to be open
  for (let i = 0; i < 40 && !$('dialog').open; i++) await wait(50);
  $$('dialog[open] button').find((b) => b.textContent === 'Use mine').click();
  await wait(400);
  check('save: Use mine saves over the other change', stored().content === 'mine again' && !editing(), stored());
  await command('open Changed');
  await wait(300);

  // :backups lists the copies kept; one is restored to the file picked, and they are deleted on the second press only
  await command('backups');
  await wait(200);
  check('backups: the vault and its copies', $('dialog').open && $('dialog h3')?.textContent === '/v/My notes.vault.db' && $$('dialog li').length === 2 && $('dialog li').textContent.includes('3.2 MB'), $('dialog').textContent);
  const dropped = () => M().calls.filter(([cmd]) => cmd === 'delete_backups').length;
  button('Delete these backups').click();
  await wait(100);
  check('backups: deleting them asks first', dropped() === 0 && $('dialog').textContent.includes('Delete 2 for good?'), $('dialog').textContent);
  button('Restore…').click();
  await wait(200);
  check('backups: restoring says where', !$('dialog').open && message().startsWith('Restored as /tmp/mock.vault.db') && dropped() === 0, message());

  // :performance is a page of Settings, in the main area: an overview of what is felt, and details folded under it
  {
    for (const k of [...M().ui.keys()]) if (k.endsWith('\0coqui.performance-details')) M().ui.delete(k);
    await command('performance');
    await wait(500);
    const page = () => $('[data-settings-page="performance"]');
    const tiles = () => $$('.perf-tile').map((t) => t.textContent);
    const more = () => $('.perf-details');
    const outside = (selector) => $$(selector).filter((e) => !more()?.contains(e));
    check('performance: :performance shows its page under Settings ▸ Vault', Boolean(page()) && page().textContent.includes('Vault') && $('.settings-menu-item[aria-current="page"]')?.textContent === 'Performance', page()?.textContent.slice(0, 200));
    check('performance: the figures of the vault now, and what is felt', tiles().some((t) => t.startsWith('Notes1,475')) && tiles().some((t) => t.startsWith('Show note p95')) && tiles().some((t) => t.includes('Search p95')), tiles());
    check('performance: the overview draws growth, scaling and time charts', outside('.perf-chart').length === 4 && outside('.perf-chart svg').length === 4, outside('.perf-chart').length);
    check('performance: the overview is of felt commands only', !outside('.perf-table').some((t) => t.textContent.includes('Open vault') || t.textContent.includes('Parse')), outside('.perf-table').map((t) => t.textContent));
    check('performance: details are folded at first', Boolean(more()) && !more().open, more()?.open);
    more().open = true;
    await wait(400);
    check('performance: details show render in its parts, opening, and the slowest statements', more().textContent.includes('Scripts and includes') && more().textContent.includes('Open vault') && Boolean($('.perf-statements tbody td', more())?.textContent.startsWith('SELECT n.id')) && $$('.perf-chart svg', more()).length === 2, more().textContent.slice(0, 200));
    check('performance: other commands are in the details', more().textContent.includes('Load note'), more().textContent.slice(0, 300));
    more().open = false;
    for (const k of [...M().ui.keys()]) if (k.endsWith('\0coqui.performance-details')) M().ui.delete(k);
    panel('notes');
    await wait(200);
  }

  // a note locked with a password: the dialog, the box in its place, its page, and nothing of it left behind
  {
    seed('L', 'Diary', 'my secret words');
    await command('open Diary');
    await wait(200);
    await command('lock-note');
    await wait(100);
    const boxes = () => $$('dialog input[type=password]');
    const fill = (...values) => values.forEach((v, i) => (boxes()[i].value = v));
    const press = async (label, ms = 300) => {
      button(label).click();
      await wait(ms);
    };
    check('locked: asks for a password twice', boxes().length === 2 && $('dialog').textContent.includes('cannot be recovered'), $('dialog').textContent);
    fill('long enough', 'long enougf');
    await press('Lock note');
    check('locked: the two must be the same', $('dialog').open && $('dialog').textContent.includes('not the same') && !M().notes.get('L').sealed, $('dialog').textContent);
    fill('short', 'short');
    await press('Lock note');
    check('locked: what the backend says is said, and the boxes are emptied', $('dialog').textContent.includes('at least 8') && boxes().every((b) => b.value === ''), $('dialog').textContent);
    fill('café password', 'café password');
    await press('Lock note', 1200);
    check('locked: the same password however its letters are made', M().notes.get('L').sealed?.password === 'café password' && !$('dialog').open, M().notes.get('L').sealed);
    check('locked: it stays open, and says so', view().includes('my secret words') && !!button('Lock now'), view());
    const kept = () => M().calls.filter(([c]) => c === 'lock_keep_page').at(-1)?.[1];
    check('locked: its page is drawn to be kept, links by title and nothing that runs', kept()?.html.includes('<a data-target="Elsewhere">e</a>') && !/onclick|<script|data-id/.test(kept().html), kept());
    await press('Lock now');
    check('locked: nothing of it is on the page or in the editor', !document.body.textContent.includes('my secret words') && view().includes('This note is locked') && !editor().state.doc.toString().includes('secret'), view());
    undo(editor());
    check('locked: and undo does not bring it back', !editor().state.doc.toString().includes('secret'), editor().state.doc.toString());
    key(document.body, 'i');
    await wait(100);
    check('locked: it cannot be edited', !editing());
    const saves = () => M().calls.filter(([c]) => c === 'save_note').length;
    const savesBefore = saves();
    await command('write');
    await wait(200);
    check('locked: nor saved over', saves() === savesBefore && M().notes.get('L').content === 'my secret words', M().notes.get('L'));
    $('.note-locked input').value = 'wrong password';
    await press('Unlock');
    check('locked: a wrong password is refused', view().includes('not the password') && !view().includes('secret'), view());
    $('.note-locked input').value = 'café password';
    await press('Unlock', 600);
    check('locked: its own opens it', view().includes('my secret words') && !$('.note-locked'), view());
    key(document.body, 'i');
    await wait(200);
    setDoc('changed words');
    const keptBefore = M().calls.filter(([c]) => c === 'lock_keep_page').length;
    await escEsc();
    await wait(600);
    check('locked: an edit is saved as its own type, and drawn again', M().notes.get('L').content === 'changed words' && $('select[name=content_type]').disabled && M().calls.filter(([c]) => c === 'lock_keep_page').length > keptBefore, M().notes.get('L'));
    await command('note-password');
    await wait(100);
    fill('café password', 'another one', 'another one');
    await press('Change password');
    check('locked: its password can be changed', M().notes.get('L').sealed.password === 'another one' && !$('dialog').open, M().notes.get('L').sealed);
    await command('remove-lock');
    await wait(100);
    fill('another one');
    await press('Remove lock');
    check('locked: and taken off', !M().notes.get('L').sealed && view().includes('changed words') && !button('Lock now'), view());
    await command('open Changed');
    await wait(200);
  }

  // a keyring: made with :keyring, joined by its tag, locked and opened as one (design/KEYRING.design.md)
  {
    const boxes = () => $$('dialog input[type=password]');
    const fill = (...values) => values.forEach((v, i) => (boxes()[i].value = v));
    const press = async (label, ms = 300) => {
      button(label).click();
      await wait(ms);
    };
    const tagBox = () => $$('#note-edit input[type=text]').find((i) => i.placeholder.startsWith('Press enter'));
    const addTag = async (t) => {
      tagBox().value = t;
      key(tagBox(), 'Enter');
      await wait(50);
    };
    const removeTag = async (t) => {
      $$('#note-edit button').find((b) => b.title === `Remove ${t}`).click();
      await wait(50);
    };
    const edit = async (name) => {
      await command(`open ${name}`);
      await wait(200);
      key(document.body, 'i');
      await wait(150);
    };
    await command('keyring Clinic');
    await wait(150);
    check('keyring: :keyring asks for its password twice', boxes().length === 2 && $('dialog').textContent.includes('Clinic'), $('dialog')?.textContent);
    fill('ward password', 'ward password');
    await press('Make keyring', 800);
    const ring = byTitleIn('Clinic');
    check('keyring: made, unlocked, and on the page', ring?.content_type === 'vnd.note-keyring' && ring.ring?.open && $('.note-header-title').textContent.includes('Clinic'), ring);
    seed('KA', 'Ward A', 'first patient');
    seed('KB', 'Ward B', 'second patient');
    for (const name of ['Ward A', 'Ward B']) {
      await edit(name);
      await addTag('Clinic');
      await escEsc();
      await wait(500);
    }
    check('keyring: a note given its tag joins it', M().notes.get('KA').sealed?.ring === ring.id && M().notes.get('KB').sealed?.ring === ring.id, [M().notes.get('KA').sealed, M().notes.get('KB').sealed]);
    check('keyring: a member is open while its keyring is, with the bar to lock it', view().includes('second patient') && !!button('Lock now'), view());
    await press('Lock now', 400);
    check('keyring: locking one member locks the keyring', view().includes('This note is locked') && !ring.ring.open, view());
    await command('open Ward A');
    await wait(200);
    check('keyring: and every member of it', view().includes('This note is locked') && !document.body.textContent.includes('first patient'), view());
    $('.note-locked input').value = 'not the password';
    await press('Unlock');
    check('keyring: a wrong password is refused', view().includes('not the password of this keyring') && !view().includes('first patient'), view());
    $('.note-locked input').value = 'ward password';
    await press('Unlock', 600);
    check('keyring: its password opens the member, and the keyring', view().includes('first patient') && ring.ring.open, view());
    await edit('Ward A');
    await removeTag('Clinic');
    await escEsc();
    await wait(300);
    check('keyring: losing its tag asks first', $('dialog').open && $('dialog').textContent.includes('out of the keyring'), $('dialog').textContent);
    await press('Take it out', 600);
    check('keyring: and the note is an ordinary one again', !M().notes.get('KA').sealed && view().includes('first patient') && !button('Lock now'), M().notes.get('KA'));
    await command('open Ward B');
    await wait(200);
    await press('Lock now', 400);
    await edit('Ward A');
    await addTag('Clinic');
    await escEsc();
    await wait(400);
    check('keyring: its tag is refused while the keyring is locked', editing() && message().includes('unlock the keyring "Clinic" first') && !M().notes.get('KA').sealed, message());
    await removeTag('Clinic');
    await escEsc();
    await wait(300);
    // an image of the keyring, shown in another note while the keyring is locked: the box to unlock it there
    M().notes.set('KI', { id: 'KI', title: 'Wound photo', content: '', content_type: 'image/png', media: true, tags: ['Clinic'], fields: [], sealed: { ring: ring.id } });
    seed('KN', 'Ward round', 'Seen today:\n\n<image note="Wound photo"/>');
    await command('open Ward round');
    await wait(400);
    const inline = () => $('#note-view .note-locked-inline');
    check("keyring: a locked image stands as its name, its keyring's, and the box to unlock it", inline()?.textContent.includes('Wound photo') && !!inline()?.querySelector('.ph-keyhole') && inline()?.textContent.includes('Clinic'), inline()?.textContent);
    inline().querySelector('input').value = 'ward password';
    inline().requestSubmit();
    await wait(600);
    check('keyring: unlocked there, the page shows the image', !inline() && !!$('#note-view img[data-locked-note="KI"]') && ring.ring.open, $('#note-view').innerHTML.slice(0, 200));
    // an image locked with a password of its own: the same box, with no keyring's name, and its own password
    M().notes.set('KP', { id: 'KP', title: 'Own photo', content: '', content_type: 'image/png', media: true, tags: [], fields: [], sealed: { password: 'photo password', open: false } });
    seed('KO', 'Own round', '<image note="Own photo"/>');
    await command('open Own round');
    await wait(400);
    check('locked: an image locked with its own password stands as its name and the box, with no keyring', inline()?.textContent.includes('Own photo') && !inline()?.querySelector('.note-locked-inline-ring'), inline()?.innerHTML);
    inline().querySelector('input').value = 'photo password';
    inline().requestSubmit();
    await wait(600);
    check('locked: its own password there shows the image', !inline() && !!$('#note-view img[data-locked-note="KP"]') && M().notes.get('KP').sealed.open, $('#note-view').innerHTML.slice(0, 200));
    for (const id of ['KA', 'KB', 'KI', 'KN', 'KP', 'KO', ring.id]) M().notes.delete(id);
    await command('open Changed');
    await wait(200);
  }

  // the header and footer of every note, and the menu in the header
  {
    seed('HF', 'Plain one', 'some words');
    await command('open Plain one');
    await wait(200);
    const rect = (q) => $(`#note-view > note > ${q}`).getBoundingClientRect();
    const [h, b, f] = ['header', '.note-body', 'footer'].map(rect);
    check('note: header, text and footer follow each other, each with its own room', h.height > 20 && f.height > 20 && h.bottom <= b.top + 0.5 && b.bottom <= f.top + 0.5, [h.bottom, b.top, b.bottom, f.top]);
    const titled = $('.note-bar > .note-header-title');
    const look = getComputedStyle(titled);
    check('note header: the title is on the right of its bar, then the icon of a note, small, strong and monospaced', titled.textContent.trim() === 'Plain one' && titled.lastElementChild?.classList.contains('ph-note') && titled === $('.note-bar').lastElementChild && look.fontWeight === '700' && look.fontSize === '12px' && look.fontFamily.includes('mono'), { html: titled.innerHTML, font: look.fontFamily });
    // the bar's buttons are on its left, Side by Side and then the menu, on one line with the sidebar's row of icons, which
    // ends at the sidebar's edge: two rows that read as one
    const row = $('aside .notes-actions').getBoundingClientRect();
    const headerBox = $('#note-view > note > header').getBoundingClientRect();
    const sidebarEdge = $('aside .aside-panel').getBoundingClientRect().right;
    const buttonsLeft = [...$('.note-bar').children].findIndex((c) => c.matches('note-header-menu')) < [...$('.note-bar').children].indexOf(titled);
    check('note header: its buttons on the left, on the line of the sidebar\'s icons, which end at the sidebar\'s edge', buttonsLeft && Math.abs(row.top - headerBox.top) < 1 && Math.abs(row.bottom - headerBox.bottom) < 1 && Math.abs(row.right - sidebarEdge) < 1, { row: [row.top, row.bottom, row.right], header: [headerBox.top, headerBox.bottom], sidebarEdge });
    seed('HI', 'With an icon', 'words');
    M().notes.get('HI').fields = [{ name: 'icon', text: 'icon:book-open' }];
    await command('open With an icon');
    await wait(200);
    check('note header: the icon is the one in the field', !!$('.note-header-title > .ph-book-open'), $('.note-header-title').innerHTML);
    await command('open Plain one');
    await wait(200);
    const bar = $('.note-bar');
    bar.style.transition = 'none';
    document.activeElement?.blur();
    const hidden = getComputedStyle(bar).opacity;
    $('.note-menu-list').showPopover();
    const labels = () => $$('.note-menu-list button').map((x) => x.textContent.trim()).join();
    check('note menu: hidden until wanted, shown with its menu, which offers to encrypt', hidden === '0' && getComputedStyle(bar).opacity === '1' && labels() === 'Encrypt Note…', { hidden, labels: labels() });
    check('note menu: nothing moved', rect('.note-body').top === b.top);
    $('.note-menu-list button').click();
    await wait(200);
    check('note menu: which asks for a password, and the menu is gone', $('dialog').open && $('dialog').textContent.includes('Plain one') && !labels(), $('dialog').textContent);
    button('Cancel').click();
    await wait(100);
    // a note is edited with i, or Edit ▸ Edit Note: the header has no button for it
    // (beside the menu is the WYSIWYG toggle, docs/How WYSIWYG mode works.rana, which is about writing, not a button to edit)
    check('note header: no edit button, only the menu inside note-header-menu', !button('Edit note') && !!$('#note-view > note > header note-header-menu') && $$('#note-view > note > header button:not(.note-edit-lock, .note-source, .note-split-toggle)').length === 1);
    key(document.body, 'i');
    await wait(200);
    check('note header: i edits the note', editing());
    await escEsc();
    await command('repl');
    await wait(400);
    check('note header: a REPL has no menu', !button('Edit note') && $('note-menu').hidden);
    await command('open Changed');
    await wait(200);
  }

  // :export draws the notes ticked, says what there is to read before it writes, and writes on the second press
  M().exported = {
    x1: '<p data-note-id="n" onclick="x()">See <a data-target="Second" href="#">it</a>, <a data-target="Gone" class="missing" title="no note titled &quot;Gone&quot; yet">gone</a> <a href="javascript:x()">js</a></p><span class="math" data-math="E = mc^2">E</span><pre><code class="language-rust">fn x() {}</code></pre><div class="ui-chart" data-chart="{&quot;type&quot;:&quot;bar&quot;,&quot;x&quot;:[&quot;p&quot;],&quot;series&quot;:[{&quot;data&quot;:[3]}]}" style="height: 200px"></div><img data-image="pic" alt="P"><img data-file="z.png"><audio data-file="s.mp3"></audio><script>x()</script><input type="checkbox" data-task-at="3" checked=""><div class="error">line 1: bad</div>',
  };
  await command('export');
  await wait(200);
  check('export: the notes, ticked as the backend says', $('dialog').open && $$('.export-list input').map((b) => b.checked).join() === 'true,true,false' && !!button('Export 2 notes…'), $('dialog').textContent);
  button('Export 2 notes…').click();
  await wait(1500);
  const exportSent = () => M().calls.filter(([cmd]) => cmd === 'export_html').at(-1)?.[1];
  check('export: what is wrong is read first', !exportSent() && $('dialog').textContent.includes('line 1: bad') && $('dialog').textContent.includes('z.png') && $('dialog').textContent.includes('s.mp3'), $('dialog').textContent);
  button('Export anyway…').click();
  await wait(500);
  const exportMade = exportSent()?.pages.find((p) => p.id === 'x1');
  check('export: links, math, code and charts are made to stand alone', exportMade?.html.includes('<a href="#/x2">it</a>') && exportMade.html.includes('<math') && exportMade.html.includes('<svg') && /<code class="language-rust"><span class/.test(exportMade.html) && exportMade.images.join() === 'pic' && exportMade.html.includes('data-image="pic"'), exportMade);
  check('export: nothing of the app or of a script is left', exportMade && !/onclick|javascript:|<script|data-note|data-chart|data-math|data-task-at|data-target|no note titled|<audio/.test(exportMade.html) && exportMade.html.includes('disabled'), exportMade?.html);
  check('export: says where', !$('dialog').open && message().startsWith('Exported to /tmp/First.html') && message().includes('not encrypted') && exportSent().codeStyle.includes('{'), message());
  M().exportTo = null;
  M().exported = {};
  await command('export');
  await wait(200);
  button('Untick these').click();
  check('export: nothing ticked, nothing to do', $$('dialog button').find((b) => b.type === 'submit')?.disabled);
  button('Tick these').click();
  button('Export 3 notes…').click();
  await wait(800);
  check('export: no place picked, the dialog stays', $('dialog').open && !!button('Export 3 notes…'), $('dialog').textContent);
  button('Cancel').click();
  await wait(100);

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
  // the start screen is the window's landing (today's journal, Settings ▸ Vault ▸ Opening), and the error outlives it
  check('B-015 failed delete, vault closed: the start screen, with the error', message() === 'cannot remove the file' && title() !== 'Changed' && $$('.notes-list-aside li').length === 0, {
    message: message(),
    title: title(),
    sidebar: $$('.notes-list-aside li').length,
  });
  // the vault goes away while a note is open: the next command that fails takes over the window
  M().fail = {};
  M().vaultGone = false;
  seed('Z', 'Zed', 'zzz');
  M().fail = { open_note: 'no vault is open' };
  M().vaultGone = true;
  await command('open Zed');
  await wait(300);
  const gone = $('.full-screen-error');
  check('start: a command failing with the vault closed is the full-screen error', gone && gone.textContent === 'No vaultno vault is open', gone && gone.textContent);
  // the window is the full-screen error now; start the app again for a page to go on with
  M().fail = {};
  M().vaultGone = false;
  await import('../main.js?restart');
  await wait(300);
  // starting fails (the vault cannot be opened): a full-screen "No vault", with the error
  M().fail = { delete_vault: 'x', list_vaults: 'no disk' };
  M().vaultGone = true;
  await emit('delete-vault');
  await wait(100);
  button('Delete vault').click();
  await wait(500);
  const full = $('.full-screen-error');
  check('start: a failed start is a full-screen error saying no vault, with the error', full && full.textContent === 'No vaultno disk', full && full.textContent);
  M().fail = {};
  M().vaultGone = false;
  await import('../main.js?repl'); // the window was the full-screen error: start the app again
  await wait(300);
  // a turn started from a REPL writes what the model has given so far into the chat note and says so (`chat:updated`): a chat
  // page that has the note open shows it, in the same box, so what is typed there stays
  seed('SC', 'Streaming chat', '> q');
  M().notes.get('SC').content_type = 'vnd.note-chat';
  await command('open Streaming chat');
  await wait(300);
  const chatBox = $('#note-view footer > .llm-composer');
  const chatSay = (payload) => Promise.all((window.__listeners['chat:updated'] || []).map((f) => f({ payload })));
  M().notes.get('SC').content = '> q\n\n<thought>\nstill thinking about it\n</thought>';
  await chatSay({ noteId: M().notes.get('SC').id });
  await wait(400);
  check(
    'chat: a chat page shows what a REPL-started turn has written into the note so far, and keeps its own box',
    view().includes('still thinking about it') && chatBox && $('#note-view footer > .llm-composer') === chatBox,
    { view: view().slice(-120), sameBox: $('#note-view footer > .llm-composer') === chatBox },
  );
  M().notes.get('SC').content = '> q\n\n<thought>\nstill thinking about it\n</thought>\n\nthe answer';
  await chatSay({ noteId: M().notes.get('SC').id });
  await wait(300);
  check('chat: and the next update, the answer', view().includes('the answer'), view().slice(-80));
  // the box is the note's footer, after the last message: in the page's flow, not laid over it
  const footBox = $('#note-view footer > .llm-composer');
  const lastMessage = $('#note-view > note > .note-body')?.lastElementChild;
  check(
    'chat: the prompt box is in the note footer, under the last message, not over it',
    footBox && getComputedStyle(footBox).position === 'static' && lastMessage && lastMessage.getBoundingClientRect().bottom <= footBox.getBoundingClientRect().top + 0.5,
    { position: footBox && getComputedStyle(footBox).position, last: lastMessage?.getBoundingClientRect().bottom, box: footBox?.getBoundingClientRect().top },
  );
  // the note fills the view even when it is short, so the footer (and the prompt box in it) is at the bottom of the view
  const viewBox = $('#note-view').getBoundingClientRect();
  const noteBox = $('#note-view > note').getBoundingClientRect();
  const footEl = $('#note-view > note > footer').getBoundingClientRect();
  check(
    'chat: the note is as tall as the view and its footer is at the bottom of it',
    noteBox.height >= viewBox.height - 0.5 && Math.abs(footEl.bottom - viewBox.bottom) <= 1 || $('#note-view').scrollHeight > $('#note-view').clientHeight,
    { view: viewBox.height, note: noteBox.height, footBottom: footEl.bottom, viewBottom: viewBox.bottom },
  );
  await chatSay({ noteId: 'some other note' });
  await wait(100);

  // Edit > Remove Thought Blocks: in a chat note, what the model thought goes; in any other note nothing changes
  seed('TC', 'Thinking chat', '> q\n\n<thought>\nhmm\n</thought>\n\nanswer');
  M().notes.get('TC').content_type = 'vnd.note-chat';
  seed('TP', 'Plain with thought', '<thought>\nkept\n</thought>\n\ntext');
  await command('open Thinking chat');
  await wait(300);
  await emit('remove-thought-blocks');
  await wait(400);
  check(
    'thoughts: Remove Thought Blocks takes them out of a chat note, saves it, and says how many',
    M().notes.get('TC').content === '> q\n\nanswer' && /Removed 1 thought block\./.test(message()),
    { content: M().notes.get('TC').content, message: message() },
  );
  await emit('remove-thought-blocks');
  await wait(300);
  check('thoughts: and a second time says there are none', /no thought blocks/.test(message()), message());
  await command('open Plain with thought');
  await wait(300);
  await emit('remove-thought-blocks');
  await wait(300);
  check('thoughts: in a note that is not a chat it says so and changes nothing', /not one/.test(message()) && M().notes.get('TP').content.includes('<thought>'), { message: message(), content: M().notes.get('TP').content });

  // a note saved with no title is given one (`Note`, `Note/1`, ...); a titled note cannot be blanked
  await emit('new-note');
  await wait(300);
  setDoc('first words');
  await escEsc();
  await wait(300);
  check('untitled: a note saved with no title is named Note, and the title box shows it', title() === 'Note' && Boolean(byTitleIn('Note')), { title: title(), notes: [...M().notes.values()].map((n) => n.title) });
  await emit('new-note');
  await wait(300);
  setDoc('second words');
  await escEsc();
  await wait(300);
  check('untitled: the next is Note/1', title() === 'Note/1' && Boolean(byTitleIn('Note/1')), title());
  key(document.body, 'i');
  await wait(200);
  setTitle('');
  await escEsc();
  await wait(300);
  check('untitled: blanking a title is refused, with the reason, and the editor stays open', /needs a title/.test(message()) && editing() && Boolean(byTitleIn('Note/1')), { message: message(), editing: editing() });
  setTitle('Note/1');
  await escEsc();
  await wait(300);
  // a REPL note: `:repl` makes one, the box runs an input, the log gets its entry, and the arrows walk back through inputs
  seed('prev', 'Previous', 'a note that was open before');
  await command('open Previous');
  await wait(150);
  await command('repl');
  await wait(300);
  const replBox = () => $('#note-view .repl-composer textarea');
  check('repl: :repl makes a REPL note with the box under its log', title().startsWith('REPL ') && replBox(), { title: title() });
  check('repl: the prompt is shown before the box', $('#note-view .repl-prompt')?.textContent === 'rana> ', $('#note-view .repl-prompt')?.textContent);
  replBox().value = '(+ 1 2)';
  key(replBox(), 'Enter');
  await wait(400);
  // what the log holds, a value a line (values one after another are drawn as one block: see the check below)
  // (each input is logged too, a line of its own above what it gave: this reads the values)
  const logged = () => $$('#note-view pre:not(:has(> code.language-rana-in))').flatMap((p) => p.textContent.split('\n')).filter((l) => l.trim());
  check('repl: Enter runs the input and the log gets just its result', JSON.stringify(logged()) === '["3"]', logged());
  check('repl: the box is empty and ready again', replBox() && replBox().value === '' && !replBox().disabled, replBox()?.value);
  replBox().value = '*last-note*';
  key(replBox(), 'Enter');
  await wait(400);
  check('repl: *last-note* is the note that was open before', JSON.stringify(logged()) === '["3","Previous"]', logged());
  {
    const pres = () => $$('#note-view .note-body > pre:not(:has(> code.language-rana-in))').map((p) => p.textContent);
    const inputs = () => $$('#note-view .note-body > pre:has(> code.language-rana-in)').map((p) => p.textContent);
    const log = [...M().notes.values()].find((n) => n.content_type === 'vnd.note-repl')?.content || '';
    check(
      'repl: each input is a line of its own above what it gave, and the values a block each',
      JSON.stringify(inputs()) === JSON.stringify(['(+ 1 2)', '*last-note*']) && JSON.stringify(pres()) === JSON.stringify(['3', 'Previous']) && (log.match(/<code>/g) || []).length === 2,
      { pres: pres(), log },
    );
  }
  key(replBox(), 'ArrowUp');
  check('repl: Up brings back the last input', replBox().value === '*last-note*', replBox().value);
  key(replBox(), 'ArrowUp');
  check('repl: and Up again the one before', replBox().value === '(+ 1 2)', replBox().value);
  key(replBox(), 'ArrowDown');
  key(replBox(), 'ArrowDown');
  check('repl: Down comes back to the empty line', replBox().value === '', replBox().value);
  // long lines wrap at the edge: in the log (a word, and a word of 400 letters) and in the box as it is typed
  replBox().value = '(long)';
  key(replBox(), 'Enter');
  await wait(400);
  const longPre = $$('#note-view pre').pop();
  const pageBox = $('#note-view').getBoundingClientRect();
  const oneLine = parseFloat(getComputedStyle(longPre).lineHeight) || 16;
  check(
    'repl: a long line in the log wraps, and does not run past the page',
    longPre.scrollWidth <= longPre.clientWidth + 1 && longPre.getBoundingClientRect().right <= pageBox.right + 1 && longPre.getBoundingClientRect().height > oneLine * 3,
    { scrollWidth: longPre.scrollWidth, clientWidth: longPre.clientWidth, height: longPre.getBoundingClientRect().height, oneLine },
  );
  replBox().value = 'a long input that goes on and on '.repeat(14);
  replBox().dispatchEvent(new Event('input', { bubbles: true }));
  const boxLine = parseFloat(getComputedStyle(replBox()).lineHeight) || 16;
  check('repl: a long input grows the box to show all of it, wrapped', replBox().offsetHeight > boxLine * 2 && replBox().scrollWidth <= replBox().clientWidth + 1, { height: replBox().offsetHeight, boxLine, sw: replBox().scrollWidth, cw: replBox().clientWidth });
  replBox().value = '';
  replBox().dispatchEvent(new Event('input', { bubbles: true }));
  check('repl: and shrinks again when it is cleared', replBox().offsetHeight < boxLine * 2, replBox().offsetHeight);
  {
    const font = (q) => { const c = getComputedStyle($(q)); return [c.fontFamily, c.fontSize, c.lineHeight, c.fontWeight].join(' | '); };
    const root = getComputedStyle(document.documentElement);
    check(
      'repl: the log, the prompt and what is typed are all the Code font as Settings has it, its size and spacing too',
      font('#note-view.repl-note pre') === font('#note-view .repl-prompt') && font('#note-view .repl-input') === font('#note-view .repl-prompt') &&
        getComputedStyle(replBox()).fontSize === root.getPropertyValue('--font-mono-size').trim(),
      { log: font('#note-view.repl-note pre'), prompt: font('#note-view .repl-prompt'), input: font('#note-view .repl-input') },
    );
  }
  replBox().value = '(car 1)';
  key(replBox(), 'Enter');
  await wait(400);
  const toast = $('#note-view .repl-toast');
  check(
    'repl: an input that fails stays in the box, with the reason in a toast and nothing added to the log',
    replBox().value === '(car 1)' && !replBox().disabled && toast && !toast.hidden && /car expects a pair/.test(toast.textContent) && logged().length === 3,
    { value: replBox()?.value, toast: toast?.textContent, hidden: toast?.hidden },
  );
  replBox().value = '(chat "hi")';
  key(replBox(), 'Enter');
  await wait(400);
  const said = $('#note-view .repl-toast');
  check(
    'repl: a chat started is said above the prompt as a notice that stays, and is not in the log',
    said && !said.hidden && said.classList.contains('notice') && /Chat X.*waiting for the model/.test(said.textContent) && logged().length === 3 && replBox().value === '',
    { text: said?.textContent, cls: said?.className, logged: logged() },
  );
  // the order on the page is: the question that was asked, how the chat is going, then the prompt; nothing is covered
  // (the prompt is in the note's footer, so what is above it is the last of the page before the footer)
  const aboveBox = $('#note-view .repl-composer').closest('footer').previousElementSibling.getBoundingClientRect();
  const sayBox = said.getBoundingClientRect();
  const rowBox = replBox().getBoundingClientRect();
  check(
    'repl: the question, then how the chat is going, then the prompt, in that order and not over each other',
    view().includes('> hi') && sayBox.top >= aboveBox.bottom - 1 && rowBox.top >= sayBox.bottom - 1,
    { above: aboveBox.bottom, say: [sayBox.top, sayBox.bottom], row: rowBox.top },
  );
  const fire = (payload) => Promise.all((window.__listeners['repl:chat'] || []).map((f) => f({ payload })));
  const replId = [...M().notes.values()].find((n) => n.content_type === 'vnd.note-repl').id;
  replBox().value = 'half typed';
  replBox().dispatchEvent(new Event('input', { bubbles: true }));
  check('repl: typing does not put a chat notice away', !$('#note-view .repl-toast').hidden, null);
  await fire({ replNoteId: replId, handle: 'h1', status: 'thinking', text: '412' });
  await wait(100);
  check('repl: a model that thinks shows how many tokens it has given and for how long', /thinking… , ?412 tokens \(\d+ s\)|thinking…, 412 tokens \(\d+ s\)/.test($('#note-view .repl-toast').textContent), $('#note-view .repl-toast').textContent);
  await fire({ replNoteId: replId, handle: 'h1', status: 'responding', text: '' });
  await wait(100);
  check('repl: the notice follows what the model is doing', /answering/.test($('#note-view .repl-toast').textContent) && !$('#note-view .repl-toast').hidden, $('#note-view .repl-toast').textContent);
  // the answer is in the log by the time the page is told it is done: the notice goes, the log shows it, and what was being typed stays
  const repl = M().notes.get(replId);
  repl.content = `${repl.content}\\n\\nThe **answer** is here`;
  await fire({ replNoteId: replId, handle: 'h1', status: 'done', text: '' });
  await wait(400);
  check(
    'repl: when the chat answers the notice goes, the answer is in the page, and the box keeps what was typed',
    $('#note-view .repl-toast').hidden && view().includes('The **answer** is here') && replBox().value === 'half typed',
    { hidden: $('#note-view .repl-toast').hidden, box: replBox()?.value, view: view().slice(-80) },
  );
  replBox().value = '';
  await fire({ replNoteId: replId, handle: 'other', status: 'error', text: 'ignored' });
  check('repl: what another chat says is not shown', $('#note-view .repl-toast').hidden, null);
  replBox().value = '(get *last-chat*)';
  key(replBox(), 'Enter');
  await wait(400);
  check('repl: what the model is doing is a notice too', /model-thinking/.test($('#note-view .repl-toast')?.textContent || '') && logged().length === 3, $('#note-view .repl-toast')?.textContent);
  replBox().value = 'x';
  replBox().dispatchEvent(new Event('input', { bubbles: true }));
  check('repl: typing again puts the toast away', $('#note-view .repl-toast').hidden, null);
  replBox().value = '';
  key(replBox(), 'p', { altKey: true, code: 'KeyP' });
  check('repl: Alt+P brings back the last input that ran (not the one that failed)', replBox().value === '(get *last-chat*)', replBox().value);
  key(replBox(), 'p', { altKey: true, code: 'KeyP' });
  check('repl: and again the one before', replBox().value === '(chat "hi")', replBox().value);
  key(replBox(), 'n', { altKey: true, code: 'KeyN' });
  check('repl: Alt+N goes forward', replBox().value === '(get *last-chat*)', replBox().value);
  key(replBox(), 'n', { altKey: true, code: 'KeyN' });
  replBox().value = '';
  replBox().value = 'one';
  key(replBox(), 'Enter', { shiftKey: true });
  await wait(100);
  check('repl: Shift+Enter does not run it', logged().length === 3, logged());
  await command('open Previous');
  await wait(200);
  check('repl: another kind of note has no REPL box', !$('#note-view .repl-composer'), $('#note-view')?.className);

  // File and Edit menu items: New Chat, New Repl, Clone, Edit Note
  seed('MN', 'Menu note', 'some text');
  await command('open Menu note');
  await wait(300);
  await emit('clone');
  await wait(400);
  check('menu: Clone copies the note under Title/1 and shows the copy', title() === 'Menu note/1' && M().notes.get('MN').content === 'some text' && Boolean(byTitleIn('Menu note/1')), { title: title(), message: message() });
  await command('open Menu note');
  await wait(300);
  await emit('clone');
  await wait(400);
  check('menu: a second Clone takes the next free title', title() === 'Menu note/2', title());
  await emit('edit-note');
  await wait(300);
  check('menu: Edit Note opens the editor', !$('#note-edit').hidden, null);
  await escEsc();
  await wait(300);
  await emit('new-chat');
  await wait(400);
  check('menu: New Chat opens a chat note', Boolean($('#note-view footer > .llm-composer')), $('#note-view')?.className);
  await emit('new-repl');
  await wait(400);
  check('menu: New Repl opens a REPL note', Boolean($('#note-view .repl-composer')), $('#note-view')?.className);

  // a model's note: the bar says how the model is, follows `model:changed`, and loads it or lets it go
  seed('MM', 'A model', '');
  M().notes.get('MM').fields = [{ name: 'model-file', text: 'a.gguf' }, { name: 'capabilities', text: 'chat tools' }];
  await command('open A model');
  await wait(300);
  const modelBar = () => $$('#note-view .model-bar');
  check('model: its note has one bar, and the model is not loaded', modelBar().length === 1 && modelBar()[0].textContent.includes('Not loaded'), modelBar().map((b) => b.textContent));
  modelBar()[0]?.querySelector('button').click();
  await wait(200);
  check('model: the button loads it', modelBar().length === 1 && M().models?.MM === 'loaded' && modelBar()[0].textContent.includes('Unload'), modelBar().map((b) => b.textContent));
  (M().models ||= {}).MM = 'unloaded';
  await Promise.all((window.__listeners['model:changed'] || []).map((f) => f({ payload: null })));
  await wait(200);
  check('model: a change in the backend is shown', modelBar().length === 1 && modelBar()[0].textContent.includes('Not loaded'), modelBar().map((b) => b.textContent));
  seed('ME', 'A projector', '');
  M().notes.get('ME').fields = [{ name: 'model-file', text: 'b.gguf' }, { name: 'capabilities', text: 'projector vision' }];
  await command('open A projector');
  await wait(300);
  check('model: a projector has no bar', modelBar().length === 0, modelBar().length);

  // macOS's smart quotes, in a field that is an expression
  {
    seed('SQ', 'Smart quotes', '');
    M().notes.get('SQ').fields = [{ name: 'a', text: '' }];
    await command('open Smart quotes');
    await wait(300);
    key(document.body, 'e');
    await wait(300);
    const typed = $('#note-edit .field-value');
    const type = (text, caret) => {
      typed.value = text;
      typed.setSelectionRange(caret, caret);
      typed.dispatchEvent(new Event('input', { bubbles: true }));
      return [typed.value, typed.selectionStart];
    };
    const said = JSON.stringify([type('@(note:read "Eye” :path)', 16), type('“Know thyself”', 3)]);
    check('quotes: in an expression they are straight and the caret stays; in other text they are left', said === JSON.stringify([['@(note:read "Eye" :path)', 16], ['“Know thyself”', 3]]), said);
    await escEsc();
    await wait(200);
  }

  // a chat: the bar on its right, with its title and settings, and the header of its note
  {
    seed('tc', '@:/template/chat', '');
    M().notes.get('tc').fields = [{ name: 'model', text: '' }, { name: 'max-tokens', text: '8192' }];
    M().withChats = true;
    await emit('new-chat');
    await wait(400);
    $('aside [data-panel="sidebar.chats"]')?.click();
    await wait(300);
    const chat = () => [...M().notes.values()].find((n) => n.title === title());
    const held = (name, n = chat()) => n?.fields.find((f) => f.name === name)?.text;
    const side = () => $('#chat-side');
    const settings = () => $('#chat-side .chat-settings');
    const bar = (bind) => settings().querySelector(`[data-bind="${bind}"]`);
    const chatBox = () => $('#note-view .llm-composer');
    const put = async (at, value) => {
      at.value = value;
      at.dispatchEvent(new Event('change', { bubbles: true }));
      await wait(300);
    };
    const box = (q) => $(q).getBoundingClientRect();
    check('chat bar: it is on the right, over the modeline, and not in the panel', settings() && !$('.aside-left .chat-settings') && box('#chat-side').left >= box('#note-view').right - 1 && box('#chat-side').bottom <= box('#modeline').top + 1 && box('#chat-side').right <= innerWidth, { side: box('#chat-side'), view: box('#note-view') });
    const keptBox = chatBox();
    await put(bar('fields.max-tokens'), '512');
    check('chat bar: a number is saved on the chat, not on the template', String(held('max-tokens')) === '512' && held('max-tokens', M().notes.get('tc')) === '8192', held('max-tokens'));
    check('chat bar: and the box being typed in stays', keptBox && chatBox() === keptBox, null);
    const without = !bar('fields.reasoning-effort');
    bar('fields.thinking').click();
    await wait(300);
    check('chat bar: the reasoning effort is there while thinking is on', without && held('thinking') === 'on' && Boolean(bar('fields.reasoning-effort')), held('thinking'));
    check('chat bar: the thinking box is the size of a box', bar('fields.thinking').getBoundingClientRect().width < 30, null);
    bar('fields.thinking').click();
    await wait(300);
    check('chat bar: and goes when it is off', held('thinking') === 'off' && !bar('fields.reasoning-effort'), held('thinking'));
    const id = chat().id;
    await put(bar('title'), 'Mine');
    check('chat bar: its title is changed there', M().notes.get(id).title === 'Mine' && title() === 'Mine' && chatBox() === keptBox, title());
    await put(bar('title'), '@:/template/chat');
    check('chat bar: one that is taken is refused and put back', title() === 'Mine' && bar('title').value === 'Mine' && document.querySelector('[role=alert]') && [...document.querySelectorAll('#app > p')].some((p) => p.textContent.includes('already exists')), bar('title').value);
    const sparkle = () => settings().querySelector('[data-chat-action="title"]');
    M().titles = 'Theirs';
    sparkle().click();
    await wait(300);
    check('chat bar: a chat with nothing in it keeps its title', title() === 'Mine', title());

    // an answer being written: the bar still works, and nothing of it undoes the answer
    const send = async (text) => {
      const cm = chatBox().querySelector('.cm-content').cmTile.view;
      cm.dispatch({ changes: { from: 0, to: cm.state.doc.length, insert: text } });
      chatBox().requestSubmit();
      await wait(200);
    };
    let answer;
    M().answering = new Promise((ok) => (answer = ok));
    await send('why tea?');
    check('chat bar: while the model answers it is not asked for a title', sparkle().getAttribute('aria-disabled') === 'true', null);
    const saves = M().calls.filter(([c]) => c === 'save_note').length;
    await put(bar('title'), 'Renamed');
    check('chat bar: a title is changed meanwhile, at once', M().notes.get(id).title === 'Renamed' && M().calls.filter(([c]) => c === 'save_note').length === saves, M().notes.get(id).title);
    answer();
    M().answering = null;
    await wait(500);
    check('chat bar: and the answer is there', $('#note-view .note-body').textContent.includes('Mock reply') && title() === 'Renamed' && sparkle().getAttribute('aria-disabled') === 'false', title());
    {
      const btn = (q) => chatBox().querySelector(q);
      const last = (c) => JSON.stringify(M().calls.filter(([k]) => k === c).at(-1)?.[1]);
      M().answering = new Promise((ok) => (answer = ok));
      check('chat buttons: with nothing being written there is Send alone', btn('.llm-send-btn').checkVisibility() && !btn('.llm-pause-btn').checkVisibility() && !btn('.llm-stop-btn').checkVisibility(), null);
      await send('and coffee?');
      check('chat buttons: while the model answers, pause and stop are in its place', !btn('.llm-send-btn').checkVisibility() && btn('.llm-pause-btn .ph-pause')?.checkVisibility() && btn('.llm-stop-btn .ph-stop')?.checkVisibility(), chatBox().outerHTML);
      btn('.llm-pause-btn').click();
      await wait(100);
      check('chat buttons: pause holds the answer and is now play', last('llm_pause') === JSON.stringify({ noteId: id, paused: true }) && btn('.llm-pause-btn .ph-play') && !document.documentElement.hasAttribute('data-working'), last('llm_pause'));
      const name = title();
      await command('open Menu note');
      await wait(300);
      const left = title() !== name && !chatBox();
      await command(`open ${name}`);
      await wait(300);
      check('chat buttons: a paused chat can be left, and is still paused when it is opened again', left && title() === name && btn('.llm-pause-btn .ph-play') && $('#note-view .llm-streaming'), [left, title()]);
      $('#modeline [data-action="toggle-mode"]').click();
      await wait(200);
      check('chat buttons: and it is not edited while it is being answered', !editing(), null);
      btn('.llm-pause-btn').click();
      await wait(100);
      check('chat buttons: play goes on', last('llm_pause') === JSON.stringify({ noteId: id, paused: false }) && btn('.llm-pause-btn .ph-pause') && document.documentElement.hasAttribute('data-working'), last('llm_pause'));
      btn('.llm-stop-btn').click();
      await wait(100);
      check('chat buttons: stop stops it, once', last('llm_stop') === JSON.stringify({ noteId: id }) && btn('.llm-stop-btn').disabled && btn('.llm-pause-btn').disabled, last('llm_stop'));
      answer();
      M().answering = null;
      await wait(500);
      check('chat buttons: and Send is back', btn('.llm-send-btn').checkVisibility() && !btn('.llm-stop-btn').checkVisibility() && $('#note-view .note-body').textContent.includes('and coffee?'), null);
    }
    let titled;
    M().titling = new Promise((ok) => (titled = ok));
    sparkle().click();
    await wait(100);
    const working = sparkle().classList.contains('working');
    titled();
    M().titling = null;
    await wait(400);
    check('chat bar: the model titles it', working && title() === 'Theirs' && bar('title').value === 'Theirs' && !sparkle().classList.contains('working'), title());
    M().fail.chat_title = 'no model set';
    sparkle().click();
    await wait(300);
    check('chat bar: when it cannot, it says why', [...document.querySelectorAll('#app > p')].some((p) => p.textContent.includes('no model set')), null);
    delete M().fail.chat_title;

    // what is being typed outlives a drawing of the bar
    bar('title').focus();
    bar('title').value = 'Half a ti';
    await put(bar('fields.max-tokens'), '600');
    check('chat bar: what is being typed in it is not lost', bar('title').value === 'Half a ti', bar('title').value);
    bar('title').value = 'Theirs';

    const prompt = bar('fields.system-prompt');
    check('chat bar: the system prompt takes the room that is left', prompt.getBoundingClientRect().height > 200 && box('#chat-side').bottom - prompt.getBoundingClientRect().bottom < 24, prompt.getBoundingClientRect().height);
    prompt.value = '@(note “Some prompt”)';
    prompt.dispatchEvent(new Event('input', { bubbles: true }));
    await put(prompt, prompt.value);
    check('chat bar: and sets the field, with an expression as it is written, its quotes straight', held('system-prompt') === '@(note "Some prompt")' && bar('fields.system-prompt').value === '@(note "Some prompt")', held('system-prompt'));
    const edge = $('#chat-side > .aside-edge');
    const look = (e, at) => ['backgroundColor', 'backgroundImage', 'boxShadow', 'borderTopColor', 'color', 'fontSize'].map((p) => getComputedStyle(e, at)[p]).join('|');
    check('chat bar: it is the same component as the sidebar, and looks the same', side().tagName === 'ASIDE' && look(side()) === look($('.aside-left')) && look(edge) === look($('.aside-left > .aside-edge')), [look(side()), look($('.aside-left'))]);
    check('chat bar: it has the glow of the sidebar, on the edge by the note', ['animationName', 'width', 'right'].every((p) => getComputedStyle(edge, '::before')[p] === getComputedStyle($('.aside-left > .aside-edge'), '::before')[p]) && getComputedStyle(edge).transform.startsWith('matrix(-1'), null);

    const wide = box('#note-view').width;
    $('#modeline [data-action="toggle-mode"]').click();
    await wait(200);
    check('modeline: a click on the mode edits', editing(), null);
    $('#modeline [data-action="toggle-mode"]').click();
    await wait(400);
    check('modeline: and again reads', !editing(), null);
    const gear = () => $('#modeline .modeline-right-settings');
    const last = gear() && box('#modeline .modeline-right').right - gear().getBoundingClientRect().right < 2 && gear().querySelector('.ph-gear-six');
    gear().click();
    await wait(100);
    check('chat bar: the gear at the end of the modeline puts it away, and the note has its room', last && !$('#chat-side button') && !side().checkVisibility() && box('#note-view').width > wide + 200, box('#note-view').width);
    gear().click();
    await wait(100);
    check('chat bar: and brings it back', side().checkVisibility() && box('#note-view').width === wide, null);

    const tokensEl = () => $('#note-view note > header .chat-tokens');
    const modelButton = () => $('#note-view note > header note-header-menu [data-chat-action="model"]');
    // a page that is not looked at runs no transitions: what it ends at
    const seen = () => {
      const bar = $('#note-view note > header .note-bar');
      bar.style.transition = 'none';
      return getComputedStyle(bar).opacity !== '0';
    };
    const over = (q) => $(q).dispatchEvent(new PointerEvent('pointerenter'));
    const out = (q) => $(q).dispatchEvent(new PointerEvent('pointerleave'));
    document.activeElement?.blur();
    const quiet = tokensEl() && modelButton() && !seen();
    const top = box('#note-view .note-body').top;
    over('#note-view .note-body');
    await wait(1500);
    out('#note-view .note-body');
    await wait(2000);
    const left = !seen();
    over('#note-view .note-body');
    await wait(2500);
    const early = !seen();
    await wait(1000);
    check('chat header: it shows when the pointer has been on the text for 3 seconds', quiet && left && early && seen(), { quiet, left, early, shown: seen() });
    {
      // a row of the note, in its flow, that stays at the top as the text scrolls, with a fade at its seam
      const view = $('#note-view');
      const row = $('#note-view note > header');
      const under = box('#note-view .note-body').top - row.getBoundingClientRect().bottom + 0.5; // the room for the fade
      const long = document.createElement('div');
      long.style.height = '3000px';
      $('#note-view .note-body').append(long);
      view.scrollTop = 1500;
      const still = Math.abs(row.getBoundingClientRect().top - view.getBoundingClientRect().top) <= 2 && view.scrollTop > 1000;
      const solid = getComputedStyle(row).backgroundColor;
      const seam = getComputedStyle(row, '::after');
      const fade = seam.backgroundImage.includes('gradient') && parseFloat(seam.height) <= under;
      view.scrollTop = 0;
      long.remove();
      check('chat header: the text begins under it, and it stays while the text scrolls, fading it at the seam and not at the top', still && fade && !/, 0\)$|transparent/.test(solid), { under, still, fade, solid });
    }
    check('chat header: and moves nothing', box('#note-view .note-body').top === top, null);
    check('chat header: it has the tokens, which the modeline has not', /^note\(\d+ tok\) think\(\d+ tok\)$/.test(tokensEl().textContent) && !$('#modeline').textContent.includes('tok'), tokensEl().textContent);
    out('#note-view .note-body'); // to the header
    const onIt = seen();
    M().pick = null;
    modelButton().click();
    await wait(200);
    check('chat header: choosing no file changes nothing', onIt && held('model') === '' && modelButton().textContent.trim() === '' && modelButton().getAttribute('aria-label') === 'Set Model', held('model'));
    M().pick = '/m/Gemma.gguf';
    modelButton().click();
    await wait(400);
    check('chat header: the button sets the model of the chat alone, and then offers to change it', held('model') === 'Gemma' && held('model', M().notes.get('tc')) === '' && modelButton().getAttribute('aria-label') === 'Change Model' && modelButton().title.includes('Gemma'), modelButton().title);
    document.activeElement?.blur();
    out('#note-view');
    await wait(400);
    check('chat header: it goes when the pointer leaves the note', !seen(), null);

    await command('open Menu note');
    await wait(300);
    check('chat: another note has neither, nor the gear', side().hidden && !tokensEl() && !modelButton() && !gear(), null);
    await command('open @:/template/chat');
    await wait(300);
    check('chat: the template has the settings of new chats', settings()?.textContent.includes('New chats') && !bar('title') && !!modelButton(), settings()?.textContent);
    key(document.body, 'i');
    await wait(200);
    check('chat: while a note is edited the bar is away', !side().checkVisibility(), null);
    await escEsc();
    await wait(300);
    M().pick = null;
    M().withChats = false;
  }

  // the setup of a model: before the first chat when new chats have none
  {
    const dialog = () => $('dialog[open] .model-setup');
    const press = async (text) => {
      [...dialog().querySelectorAll('button')].find((b) => b.textContent === text)?.click();
      await wait(250);
    };
    const said = () => M().calls.filter(([c]) => c === 'setup_save').at(-1)?.[1];
    const choice = (q, gb, fit) => ({ name: `m-${q}.gguf`, quantization: q, size: gb * 1e9, fit, files: [{}] });
    const modelOf = (repo, choices, best, eyes) => ({ repo, title: repo.split('/')[1], author: 'x', license: 'mit', downloads: 5200, choices, best, projectors: eyes ? [{ path: 'mmproj.gguf', size: 1e9 }] : [] });
    const found = { models: [modelOf('x/A', [choice('Q4_K_M', 5, 'well'), choice('Q6_K', 8, 'well')], 1, true), modelOf('x/B', [choice('Q2_K', 90, 'tight')], 0, false)], too_big: 3, unsupported: 0, gated: 1, unread: 0 };
    M().setup = { needed: true, folder: '/m', machine: { gpu: 'GPU', memory: 2 ** 37, budget: 2 ** 36, disk: 1e12 }, found: { uncensored: found }, download: { state: 'idle' }, projectors: [{ path: '/m/eye.gguf', file: 'eye.gguf', size: 9e8, name: 'Own' }] };
    const searches = () => M().calls.filter(([c]) => c === 'setup_search').map(([, a]) => a);
    await command('open Menu note');
    await wait(300);
    await emit('new-chat');
    await wait(300);
    const cards = () => [...dialog().querySelectorAll('.setup-card')];
    check('setup: a new chat with no model shows what this computer is, and asks nothing of the internet', dialog()?.textContent.includes('GPU, 128 GB of memory. A model can use 64 GB') && searches().length === 0, dialog()?.textContent);
    await press('Uncensored');
    check('setup: a search shows what fits, and how many do not', JSON.stringify(searches()) === JSON.stringify([{ words: 'uncensored', order: 'downloads' }]) && cards().map((c) => c.dataset.repo).join() === 'x/A,x/B' && dialog().textContent.includes('3 too big for this computer; 1 asking for an account'), dialog().textContent);
    check('setup: the disk is said in TB', dialog().textContent.includes('1.0 TB of disk'), dialog().textContent);
    check('setup: one that barely fits says so', cards()[1].textContent.includes('Barely fits') && !cards()[0].textContent.includes('Barely fits'), null);
    M().fail.setup_search = 'no internet';
    await press('Coding');
    check('setup: a search that fails says why', dialog().textContent.includes('no internet'), dialog().textContent);
    delete M().fail.setup_search;
    await press('Uncensored');
    cards()[0].click();
    await wait(100);
    const said1 = dialog().textContent;
    check('setup: what would be downloaded, and from where, is said before it is', said1.includes('huggingface.co/x/A') && said1.includes('9.0 GB') && said1.includes('mit') && dialog().querySelector('[name=choice]').value === 'm-Q6_K.gguf' && !M().calls.some(([c]) => c === 'setup_download'), said1);
    dialog().querySelector('[name=choice]').selectedIndex = 0;
    dialog().querySelector('[name=choice]').dispatchEvent(new Event('change'));
    check('setup: another version has its own size', dialog().textContent.includes('6.0 GB'), dialog().textContent);
    await press('Download');
    check('setup: a download shows how far it is', dialog().querySelector('progress')?.value === 0.25 && JSON.stringify(M().calls.findLast(([c]) => c === 'setup_download')[1]) === JSON.stringify({ repo: 'x/A', choice: 'm-Q4_K_M.gguf', projector: 'mmproj.gguf', folder: '/m' }), dialog().textContent);
    await press('Hide');
    check('setup: hidden, the download goes on', !dialog() && M().setup.download.state === 'running', null);
    await command('model-setup');
    await wait(300);
    check('setup: and opened again it is there', dialog()?.querySelector('progress'), null);
    Object.assign(M().setup.download, { state: 'failed', error: 'the download broke off' });
    await wait(700);
    check('setup: a failure says why, and can be tried again', dialog().textContent.includes('broke off') && dialog().textContent.includes('Try again'), dialog().textContent);
    await press('Try again');
    Object.assign(M().setup.download, { state: 'done', path: '/m/a.gguf', projector_path: '/m/a-eye.gguf' });
    await wait(800);
    check('setup: what was downloaded is shown with its own projector, not another of the same name', [...dialog().querySelectorAll('[name=mmproj]')].map((r) => r.value).join() === ',/m/a-eye.gguf' && !said(), dialog().textContent);
    await press('Use this model');
    await wait(300);
    check('setup: it is saved with its projector', JSON.stringify(said()) === JSON.stringify({ path: '/m/a.gguf', mmproj: '/m/a-eye.gguf', settings: [] }), said());

    Object.assign(M().setup, { needed: true, download: { state: 'idle' } });
    await command('open Menu note');
    await wait(300);
    await emit('new-chat');
    await wait(300);
    M().pick = '/m/own.gguf';
    dialog().querySelector('.setup-own').click();
    await wait(300);
    const temperature = dialog().querySelector('[name=temperature]');
    check('setup: a file that is there is shown with a projector that says it is for it', dialog().querySelector('[name=mmproj]:checked')?.value === '/m/eye.gguf' && temperature.value === '0.7', dialog().textContent);
    dialog().querySelector('[name=mmproj][value=""]').click();
    temperature.value = '0.2';
    M().fail.setup_save = 'no room';
    await press('Use this model');
    check('setup: a failure to save keeps what was typed', dialog()?.textContent.includes('no room') && temperature.value === '0.2', dialog()?.textContent);
    delete M().fail.setup_save;
    await press('Use this model');
    await wait(400);
    check('setup: only what was changed is sent, and the projector only if it is chosen', JSON.stringify(said()) === JSON.stringify({ path: '/m/own.gguf', mmproj: null, settings: [['temperature', '0.2']] }), said());
    check('setup: and then the chat opens', !dialog() && Boolean($('#note-view footer > .llm-composer')), title());

    M().setup.needed = true;
    await command('open Menu note');
    await wait(300);
    await emit('new-chat');
    await wait(300);
    await press('Not now');
    await wait(300);
    check('setup: "Not now" opens the chat with no model', !dialog() && Boolean($('#note-view footer > .llm-composer')), title());
    await emit('new-chat');
    await wait(300);
    check('setup: and it does not ask again', !dialog(), null);
    M().pick = null;
    M().setup = null;
  }

  // events: a script's (display :toast ...) arrives on the one channel, and the page shows it where it is told, or at the pointer
  const fireEvent = (event) => Promise.all((window.__listeners['coqui:event'] || []).map((f) => f({ payload: event })));
  window.dispatchEvent(new PointerEvent('pointermove', { clientX: 150, clientY: 120 }));
  await fireEvent({ topic: 'display', payload: { kind: 'toast', text: 'Hello, world!' } });
  const toasts = $$('.toast');
  check('event: display :toast shows the text', toasts.length === 1 && toasts[0].textContent === 'Hello, world!', toasts.map((t) => t.textContent));
  const near = toasts[0]?.getBoundingClientRect();
  check('event: a toast with no place is at the pointer', near && Math.abs(near.left - 162) < 2 && Math.abs(near.top - 132) < 2, near && [near.left, near.top]);
  await fireEvent({ topic: 'display', payload: { kind: 'toast', text: 'There', x: 100, y: 300 } });
  const there = $$('.toast').find((t) => t.textContent === 'There')?.getBoundingClientRect();
  check('event: a toast with x and y is there', there && Math.abs(there.left - 100) < 2 && Math.abs(there.top - 300) < 2, there && [there.left, there.top]);
  await fireEvent({ topic: 'nobody-listens', payload: {} });
  await fireEvent({ topic: 'display', payload: { kind: 'unknown' } });
  check('event: a topic or kind nobody shows is left alone', $$('.toast').length === 2, $$('.toast').length);
  for (const t of $$('.toast')) t.click(); // a click puts a toast away

  // an MCP client wrote a note: the modeline says so for a while, and pressing it opens the note
  {
    seed('mcp-g', 'Groceries', 'eggs');
    await fireEvent({ topic: 'vault', payload: { noteId: 'mcp-g', title: 'Groceries', action: 'created', by: 'mcp' } });
    await wait(100);
    const notice = () => $('#modeline .modeline-notice');
    check('mcp: a note a client wrote is said in the modeline', !notice().hidden && notice().textContent === 'MCP created “Groceries”' && !!notice().querySelector('.ph-plugs-connected'), notice()?.textContent);
    notice().click();
    await wait(300);
    check('mcp: pressing the notice opens the note, and puts the notice away', title() === 'Groceries' && notice().hidden, { title: title(), hidden: notice().hidden });
    await fireEvent({ topic: 'vault', payload: { noteId: 'gone', title: 'Old list', action: 'deleted', by: 'mcp' } });
    await wait(100);
    check('mcp: a deleted note is said, and is not a button', notice().textContent === 'MCP deleted “Old list”' && !notice().dataset.action, notice().textContent);
    await fireEvent({ topic: 'vault', payload: { noteId: 'mcp-g' } });
    await wait(100);
    check('mcp: a change that is not a client’s says nothing new', notice().textContent === 'MCP deleted “Old list”');
    $('#modeline .modeline-notice').hidden = true;
  }

  // the Notes panel: every note in one list, a search box over the vault, and tables of contents
  {
  panel('notes');
  await wait(120);
  const listedNotes = () => $$('aside .notes-panel-body a[data-id]').map((a) => a.textContent);
  const put = (id, title, content, content_type, tags, modified) => M().notes.set(id, { id, title, content, content_type, tags, fields: [], modified });
  put('np-old', 'Older soup', 'leeks and potatoes', 'text/vnd.rana', [], '2026-01-01T00:00:00Z');
  put('np-new', 'Apple pie', 'crust', 'text/vnd.rana', [], '2026-12-01T00:00:00Z');
  put('np-chat', 'A soup chat', 'soup', 'vnd.note-chat', [], '2026-12-02T00:00:00Z');
  $('aside .notes-order').click(); // by title
  await wait(120);
  const byTitle = listedNotes();
  check('notes panel: by title, and chats are left to their own panel', byTitle.indexOf('Apple pie') < byTitle.indexOf('Older soup') && !byTitle.includes('A soup chat'), byTitle);
  $('aside .notes-order').click(); // newest first
  await wait(120);
  const newest = listedNotes();
  check('notes panel: newest change first', newest.indexOf('Apple pie') < newest.indexOf('Older soup'), newest);
  // a locked note's title is a fixed row of bullets against eyes over a shoulder, and the title when its row is pointed at
  M().notes.set('np-locked', { id: 'np-locked', title: 'Locked diary', content: 'kept', content_type: 'text/vnd.rana', tags: [], fields: [], modified: '2026-11-30T00:00:00Z', sealed: { password: 'x', open: false } });
  $('aside .notes-order').click();
  await wait(120);
  $('aside .notes-order').click();
  await wait(120);
  const linkOf = (id) => $$('aside .notes-panel-body a[data-id]').find((a) => a.dataset.id === id);
  const lockedLink = linkOf('np-locked');
  const mask = lockedLink?.querySelector('.locked-mask');
  const label = lockedLink?.querySelector('.locked-label');
  const clip = label && getComputedStyle(label).clipPath;
  check(
    "notes panel: a locked note's title shows as [●●●●●●], and is still there for a screen reader",
    mask?.textContent === '[●●●●●●]' && mask.getAttribute('aria-hidden') === 'true' && label?.textContent === 'Locked diary' && clip === 'inset(50%)' && linkOf('np-new').textContent === 'Apple pie',
    { mask: mask?.textContent, clip },
  );
  const searchBox = $('aside .notes-search');
  const typeIn = async (text) => {
    searchBox.value = text;
    searchBox.dispatchEvent(new Event('input', { bubbles: true }));
    await wait(300);
  };
  await typeIn('potat');
  const hits = $$('aside .notes-panel-body li.hit');
  check(
    'notes panel: the search box finds a word by how it starts, and marks it',
    hits.length === 1 && hits[0].querySelector('a').textContent === 'Older soup' && hits[0].querySelector('mark')?.textContent === 'potat',
    hits.map((h) => h.textContent),
  );
  key(searchBox, 'Escape');
  await wait(150);
  check('notes panel: Esc in the box empties it and the list is back', searchBox.value === '' && listedNotes().length === newest.length, { value: searchBox.value, n: listedNotes().length });
  put('np-toc', 'Kitchen', '* Recipes\n** [[Older soup]]\n** [[Apple pie]]\n* [[Shopping]]', 'text/vnd.rana', ['TOC'], '2026-01-02T00:00:00Z');
  panel('files');
  await wait(80);
  panel('notes');
  await wait(150);
  const views = $$('aside .notes-view option').map((o) => o.textContent);
  check('notes panel: a note tagged TOC is offered as a view', JSON.stringify(views) === '["All notes","Kitchen"]', views);
  const picker = $('aside .notes-view');
  const show = async (value) => {
    picker.value = value;
    picker.dispatchEvent(new Event('change', { bubbles: true }));
    await wait(150);
  };
  await show('np-toc');
  const branch = $('aside .toc-page li.toc-branch');
  check(
    'notes panel: a table of contents is its page, a list item with a list under it folds',
    branch && branch.textContent.includes('Recipes') && $$('aside .toc-page a[data-target]').map((a) => a.dataset.target).join() === 'Older soup,Apple pie,Shopping' && $('aside .notes-order').hidden,
    $('aside .notes-panel-body')?.innerHTML.slice(0, 300),
  );
  branch?.querySelector('.toc-fold').click();
  await wait(50);
  panel('files');
  await wait(80);
  panel('notes');
  await wait(150);
  check('notes panel: a branch folded stays folded when the panel is drawn again', $('aside .toc-page li.toc-branch')?.classList.contains('folded'), $('aside .toc-page')?.innerHTML.slice(0, 200));
  await typeIn('crust');
  const inToc = $$('aside .notes-panel-body li.hit a').map((a) => a.textContent);
  check('notes panel: a search with a table of contents open finds the notes in it', JSON.stringify(inToc) === '["Apple pie"]', inToc);
  key(searchBox, 'Escape');
  await show('all');
  for (const id of ['np-old', 'np-new', 'np-chat', 'np-toc', 'np-locked']) M().notes.delete(id);
  }

  // pasting an image outside note edit mode stages it in the modal and views the saved image note on close
  {
    const fireImagePaste = (target) => {
      const file = new File([new Uint8Array([137, 80, 78, 71])], 'clip.png', { type: 'image/png' });
      const ev = new Event('paste', { bubbles: true, cancelable: true });
      Object.defineProperty(ev, 'clipboardData', {
        value: {
          items: [{ kind: 'file', type: 'image/png', getAsFile: () => file }],
          files: [file],
          getData: () => '',
        },
      });
      target.dispatchEvent(ev);
      return ev;
    };
    const fireTextPaste = (target, text) => {
      const ev = new Event('paste', { bubbles: true, cancelable: true });
      Object.defineProperty(ev, 'clipboardData', {
        value: { items: [], files: [], getData: (t) => (t === 'text/plain' ? text : '') },
      });
      target.dispatchEvent(ev);
      return ev;
    };

    // view mode: paste -> staging modal -> save -> views the new image note
    seed('VP', 'View Paste Host', 'just reading');
    await openByTitle('View Paste Host');
    await wait(150);
    const evView = fireImagePaste(document.body);
    await wait(200);
    const modal1 = $('dialog.paste-image-modal');
    check('paste image: view mode opens the staging modal', Boolean(evView.defaultPrevented && modal1?.open), { prevented: evView.defaultPrevented, open: modal1?.open });
    if (modal1) {
      const titleInput = modal1.querySelector('input[name="title"]');
      titleInput.value = 'Pasted From View.png';
      modal1.querySelector('button.paste-image-save-btn').click();
      await wait(250);
    }
    check('paste image: saving the staging modal views the new image note', !$('dialog.paste-image-modal') && !editing() && title() === 'Pasted From View.png' && Boolean($('#note-view img')), { title: title(), editing: editing(), modal: Boolean($('dialog.paste-image-modal')) });
    const mediaImg = $('#note-view img');
    check('image note: fits to window by default and toggles actual size on click', $('#note-view').classList.contains('media-note') && !$('#note-view').classList.contains('media-expanded'), { classes: $('#note-view').className });
    mediaImg?.click();
    check('image note: clicking expands to actual size', $('#note-view').classList.contains('media-expanded'), { classes: $('#note-view').className });
    mediaImg?.click();
    check('image note: clicking again returns to fit-to-window', !$('#note-view').classList.contains('media-expanded'), { classes: $('#note-view').className });

    // REPL mode: text paste is left alone, image paste opens the staging modal and views the saved image note
    await emit('new-repl');
    await wait(250);
    const replInput = $('textarea.repl-input');
    const evReplText = fireTextPaste(replInput || document.body, '(+ 1 2)');
    await wait(100);
    check('paste image: plain text paste in REPL is not intercepted', !evReplText.defaultPrevented && !$('dialog.paste-image-modal'), { prevented: evReplText.defaultPrevented });
    const evReplImg = fireImagePaste(replInput || document.body);
    await wait(200);
    const modal2 = $('dialog.paste-image-modal');
    check('paste image: image paste in REPL opens the staging modal', Boolean(evReplImg.defaultPrevented && modal2?.open), { prevented: evReplImg.defaultPrevented, open: modal2?.open });
    if (modal2) {
      const titleInput = modal2.querySelector('input[name="title"]');
      titleInput.value = 'Pasted From Repl.png';
      modal2.querySelector('button.paste-image-save-btn').click();
      await wait(250);
    }
    check('paste image: saving from REPL views the new image note', !$('dialog.paste-image-modal') && !editing() && title() === 'Pasted From Repl.png' && Boolean($('#note-view img')), { title: title(), editing: editing() });

    // edit mode: document paste does NOT open the staging modal (note editor keeps its own flow)
    await openByTitle('View Paste Host');
    await wait(150);
    key(document.body, 'i');
    await wait(150);
    fireImagePaste(document.body);
    await wait(200);
    check('paste image: edit mode does not open the staging modal', editing() && !$('dialog.paste-image-modal'), { editing: editing(), modal: Boolean($('dialog.paste-image-modal')) });
    key(document.body, 'Escape');
    await wait(40);
    key(document.body, 'Escape');
    await wait(200);
  }

  return out;
}
