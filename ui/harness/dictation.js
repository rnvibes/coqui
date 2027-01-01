// The cursor as a record button, in a chat's box and in a note edited as its page. What is said is the fake's (`M.said`, and
// `M.saidLast` when it is stopped).

import { $, M, command, editing, editor, emit, escEsc, key, message, seed, title, wait } from './drive.js';

export async function runDictation() {
  const out = [];
  window.__checks = out;
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  await wait(300);
  await emit('new-chat');
  await wait(400);

  const form = () => $('#note-view .llm-composer');
  let box = () => $('.cm-content', form()).cmTile.view; // the editor at hand: the chat's, then the note's
  const text = () => box().state.doc.toString();
  const cursor = () => box().state.selection.main.head;
  const mic = () => $('.cm-mic', box().dom);
  const shown = () => mic().classList.contains('shown');
  const listening = () => mic().dataset.state === 'live';
  const send = () => $('.llm-send-btn', form());
  const sent = () => M().calls.filter((c) => c[0] === 'llm_chat').length;
  const put = (doc, at) => box().dispatch({ changes: { from: 0, to: text().length, insert: doc }, selection: { anchor: at } });
  const say = async (words) => {
    M().draft = null;
    M().said = [words];
    await wait(100);
    for (let i = 0; i < 100 && $('.dictated', box().dom); i++) await wait(20); // it is typed out
  };
  const place = () => {
    const c = box().coordsAtPos(cursor());
    return { x: c.left, y: (c.top + c.bottom) / 2 };
  };
  const mouse = (type, { x, y }, target = box().contentDOM, init = {}) => target.dispatchEvent(new MouseEvent(type, { clientX: x, clientY: y, bubbles: true, cancelable: true, ...init }));
  const hover = async () => {
    const p = place();
    mouse('mousemove', { x: p.x + 60, y: p.y });
    mouse('mousemove', p);
    await wait(250);
  };
  const press = async () => {
    if (!listening()) await hover();
    const on = listening();
    mic().click();
    await wait(150);
    for (let i = 0; i < 100 && on && mic().dataset.state !== 'idle'; i++) await wait(20); // the last words are typed out
  };
  const glow = () => getComputedStyle($('.llm-composer-editor', form()));

  check('there is no button for it beside Send', form() && !form().querySelector('.llm-composer-controls .ph-microphone'), form()?.innerHTML.slice(-300));
  put('some words here', 10);
  box().focus();
  await wait(50);

  // when it is a microphone, and when it stays a cursor
  mouse('mousemove', place());
  await wait(300);
  check('the pointer is on the cursor because it was just put there: it stays a cursor', !shown(), null);
  mouse('mousemove', { x: place().x + 60, y: place().y });
  mouse('mousemove', place());
  await wait(50);
  const early = shown();
  mouse('mousemove', { x: place().x + 60, y: place().y });
  await wait(250);
  check('the pointer passing over it does nothing', !early && !shown(), { early });
  await hover();
  const timing = getComputedStyle(mic()).transition;
  for (const a of mic().getAnimations()) a.finish(); // a pane nobody looks at does not move them
  const r = mic().getBoundingClientRect();
  const p = place();
  check('resting on it, it is a round microphone, where the cursor was', shown() && mic().querySelector('.ph-microphone') && Math.abs(r.width - 22) < 1 && Math.abs((r.left + r.right) / 2 - p.x) < 2 && Math.abs((r.top + r.bottom) / 2 - p.y) < 2 && getComputedStyle(mic()).borderRadius === '50%', { shown: shown(), r, p });
  check('and the cursor itself is not drawn meanwhile', getComputedStyle($('.cm-cursor-primary', box().dom)).visibility === 'hidden', null);
  check('it takes 0.2 seconds, easing out', timing.includes('transform 0.2s ease-out'), timing);
  mouse('mousemove', { x: p.x + 40, y: p.y });
  await wait(20);
  check('the pointer leaves: a cursor again', !shown(), null);
  await hover();
  key(box().contentDOM, 'Shift');
  check('a key: a cursor again', !shown(), null);
  await hover();
  mouse('mousedown', place(), mic());
  mouse('mousemove', { x: box().coordsAtPos(4).left, y: p.y }, document);
  mouse('mouseup', { x: box().coordsAtPos(4).left, y: p.y }, document);
  mic().click();
  await wait(100);
  check('a press that is dragged selects from the cursor, and does not record', !listening() && box().state.selection.main.from === 4 && box().state.selection.main.to === 10, { sel: box().state.selection.main, on: listening() });

  // talking
  put('', 0);
  const calm = glow().borderColor;
  await press();
  check('pressed, it is a stop button, and the box has a glow that moves', listening() && mic().querySelector('.ph-stop') && glow().borderColor !== calm && glow().animationName === 'recording-breath', { border: glow().borderColor, anim: glow().animationName });
  await say('First words.');
  check('what is said is in the box while you talk', text() === 'First words.', text());
  await say('Then more.');
  check('and the next phrase goes on in the same paragraph', text() === 'First words. Then more.', text());
  box().measure(); // a pane nobody looks at puts it off
  const m = mic().getBoundingClientRect();
  check('the stop button and the cursor go along with the words', cursor() === text().length && Math.abs((m.left + m.right) / 2 - place().x - 14) < 2, { at: cursor(), m, p: place() });
  key(box().contentDOM, 'Enter');
  await wait(50);
  check('Enter and Send do nothing meanwhile', !sent() && send().disabled && text() === 'First words. Then more.', { sent: sent(), text: text() });
  box().dispatch({ changes: { from: 0, insert: 'Typed: ' } });
  M().saidLast = 'The end.';
  await press();
  check('stopped: the last of it is there, nothing is sent', text() === 'Typed: First words. Then more. The end.' && !sent(), text());
  check('the cursor is a cursor again, at its end, in the box', cursor() === text().length && document.activeElement === box().contentDOM && !shown(), { at: cursor(), of: text().length, focus: document.activeElement?.className, shown: shown() });
  check('the glow is gone and Send works', glow().animationName !== 'recording-breath' && !send().disabled, glow().animationName);
  key(box().contentDOM, 'z', { metaKey: true, ctrlKey: !/Mac/.test(navigator.platform), keyCode: 90 });
  check('one undo takes back one phrase', text() === 'Typed: First words. Then more.', text());

  // as it is said: drawn at the cursor, and not in the text until the phrase ends
  const drawing = () => $('.dictated', box().dom)?.textContent ?? '';
  put('', 0);
  await press();
  M().draft = { settled: '', faint: 'hint' };
  await wait(150);
  const hint = $('.cm-placeholder', box().dom);
  check('nothing is left of the box\'s hint under the words', !hint || !hint.getClientRects().length, null);
  M().draft = null;
  M().saidLast = '';
  await press();
  put('Note:', 5);
  await press();
  const lengths = new Set();
  M().draft = { settled: '', faint: 'wreck a nice beach today' };
  for (let i = 0; i < 40; i++) {
    lengths.add(drawing().length);
    await wait(16);
  }
  const fainter = () => Number(getComputedStyle($('.dictated-faint', box().dom)).opacity);
  check('the words type themselves as you say them, faint while they may change', drawing() === ' wreck a nice beach today' && (document.hidden || lengths.size > 4) && $('.dictated-faint', box().dom).textContent.includes('beach') && fainter() < 0.6, { drawn: drawing(), steps: lengths.size });
  check('and are not in the text yet', text() === 'Note:', text());
  box().measure();
  const went = mic().getBoundingClientRect();
  const end = $('.dictated', box().dom).getBoundingClientRect();
  check('the stop button goes along with them', Math.abs((went.left + went.right) / 2 - end.right - 14) < 2, { went, end });
  M().draft = { settled: 'recognize speech', faint: 'today' };
  await wait(300);
  check('words heard better are put right, and those that stay are not faint', drawing() === ' recognize speech today' && $('.dictated-faint', box().dom).textContent === ' today', drawing());
  await say('Recognize speech today.');
  check('the phrase ends: it is in the text, once, and nothing is drawn', text() === 'Note: Recognize speech today.' && !drawing() && cursor() === text().length, { text: text(), drawn: drawing() });
  M().draft = { settled: 'left', faint: 'over' };
  await wait(200);
  M().draft = null;
  M().saidLast = '';
  M().alarm = 'This Mac may be too slow for the timing this was made for.';
  await wait(150);
  check('a slow machine is said to be', message().includes('may be too slow'), message());
  await press();
  check('stopped with nothing more heard: nothing is left drawn', text() === 'Note: Recognize speech today.' && !drawing(), { text: text(), drawn: drawing() });
  key(box().contentDOM, 'z', { metaKey: true, ctrlKey: !/Mac/.test(navigator.platform), keyCode: 90 });
  check('one undo takes back the phrase, however often it was redrawn', text() === 'Note:', text());

  // in the middle of a text
  put('before after', 6);
  M().saidLast = 'between';
  await press();
  await press();
  check('said in the middle of a text, it goes there, and the cursor after it', text() === 'before between after' && cursor() === 14, { text: text(), at: cursor() });

  // by the keys
  put('', 0);
  M().saidLast = 'by key';
  const keys = () => key(box().contentDOM, 'd', { metaKey: /Mac/.test(navigator.platform), ctrlKey: !/Mac/.test(navigator.platform), shiftKey: true, keyCode: 68 });
  keys();
  await wait(150);
  const began = listening();
  keys();
  await wait(500);
  check('Cmd+Shift+D starts it and stops it', began && text() === 'by key', { began, text: text() });

  // Vim: from normal mode, where the cursor is on the last letter
  $('.llm-vim-switch input', form()).click();
  await wait(50);
  put('abc', 2);
  key(box().contentDOM, 'Escape');
  box().dispatch({ selection: { anchor: 2 } });
  M().saidLast = 'def';
  await press();
  await press();
  check('with Vim keys it goes after the letter the cursor is on, and you can type on', text() === 'abc def' && cursor() === 7 && box().cm?.state.vim.insertMode, { text: text(), at: cursor(), vim: box().cm?.state.vim?.insertMode });
  $('.llm-vim-switch input', form()).click();
  box().focus();

  // what goes wrong is said, and what was there stays
  M().noMicrophone = 'Coqui may not use the microphone.';
  await press();
  check('with no microphone it says so and is as it was', message().includes('may not use the microphone') && !listening() && !form().dataset.recording && text() === 'abc def', { msg: message(), text: text() });
  delete M().noMicrophone;
  M().saidLast = '';
  M().saidMissed = true;
  await press();
  await press();
  check('what was not understood is said to be missing', message().includes('not understood') && text() === 'abc def', message());
  delete M().saidMissed;

  // left while it listens
  await press();
  const heard = listening();
  await emit('new-note');
  await wait(400);
  check('when the chat is left the microphone goes off, and the note now open keeps the cursor', heard && (M().dictation.cancelled || M().dictation.stopped) && !document.activeElement?.closest('.llm-composer'), { heard, d: M().dictation });

  // a note, edited as its page
  if (editing()) await escEsc();
  seed('DIC', 'Spoken', 'First line\n\nlast line');
  seed('DIC2', 'Other', 'untouched');
  const kept = () => M().notes.get('DIC').content;
  await command('open Spoken');
  await wait(300);
  key(document.body, 'i');
  await wait(300);
  box = editor;
  box().dispatch({ selection: { anchor: 10 } });
  box().focus();
  await wait(50);
  check('note: its cursor is 3px wide, to be pointed at', getComputedStyle($('.cm-cursor-primary', box().dom)).borderLeftWidth === '3px', getComputedStyle($('.cm-cursor-primary', box().dom)).borderLeftWidth);
  M().saidLast = 'and the end.';
  await press();
  await say('is spoken');
  check('note: its cursor is a record button too', listening() && text() === 'First line is spoken\n\nlast line', { on: listening(), text: text() });
  await press();
  check('note: stopped, the cursor is after what was said', text() === 'First line is spoken and the end.\n\nlast line' && cursor() === text().indexOf('\n') && !shown(), { text: text(), at: cursor() });
  M().saidLast = 'Said last.';
  box().dispatch({ selection: { anchor: text().length } });
  await press();
  await escEsc();
  await wait(400);
  check('note: Esc Esc while it listens waits for the last words, and saves them', !editing() && kept().endsWith('last line Said last.') && M().dictation.stopped, kept());

  // another note is opened: nothing said for the one is written in the other
  key(document.body, 'i');
  await wait(300);
  await press();
  const on = listening();
  await emit('new-note');
  M().said = ['stray words'];
  await wait(400);
  check('note: when another is opened the microphone goes off, and nothing is written in it', on && (M().dictation.cancelled || M().dictation.stopped) && !text().includes('stray') && !text().includes('Said last'), { on, text: text(), d: M().dictation });

  // the plain text has none
  await escEsc();
  await command('open Other');
  await wait(300);
  key(document.body, 'i');
  await wait(300);
  key(editor().contentDOM, 'i', { metaKey: /Mac/.test(navigator.platform), ctrlKey: !/Mac/.test(navigator.platform), shiftKey: true, keyCode: 73 });
  await wait(300);
  box().focus();
  await hover();
  check('note: as plain Rana text its cursor is only a cursor', title() === 'Other' && editing() && !shown(), { title: title(), editing: editing(), shown: shown() });
  delete M().saidLast;
  return out;
}
