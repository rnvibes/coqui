// Cmd+Shift+Enter in the editor: one more sentence at the cursor (ui/write-on.js), with a model that says "Sentence N.".
import { $, M, command, editing, editor, escEsc, key, message, seed, setDoc, wait } from './drive.js';

export async function runWriteOnChecks() {
  const out = [];
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  const press = async (ms = 500) => { key(editor().contentDOM, 'Enter', { metaKey: true, ctrlKey: !/Mac/.test(navigator.platform), shiftKey: true, keyCode: 13 }); await wait(ms); };
  const typed = () => $('#note-edit .write-on')?.textContent ?? '';
  const text = () => editor().state.doc.toString();
  const at = (anchor, head = anchor) => editor().dispatch({ selection: { anchor, head } });
  const head = () => editor().state.selection.main.head;
  const asked = () => M().wroteOn ?? [];
  const begin = async (doc, cursor = doc.length) => { M().wroteOn = []; setDoc(doc); at(cursor); await wait(30); };
  const undo = async () => { key(editor().contentDOM, 'z', { metaKey: true, ctrlKey: !/Mac/.test(navigator.platform), keyCode: 90 }); await wait(40); };

  await wait(300);
  if (editing()) await escEsc();
  seed('won', 'Whales', 'x');
  await command('open Whales');
  await wait(200);
  key(document.body, 'i');
  await wait(200);

  await begin('Why do whales sing?');
  await press();
  check('a sentence goes in at the end', text() === 'Why do whales sing? Sentence 1.', text());
  check('and the cursor is after it', head() === text().length, head());
  await press();
  check('the next press asks with the sentence in place', asked()[1] === 'Why do whales sing? Sentence 1.' && text().endsWith(' Sentence 1. Sentence 2.'), asked());
  await undo();
  check('one undo takes back one sentence', text() === 'Why do whales sing? Sentence 1.', text());
  await undo();
  check('and the next the other', text() === 'Why do whales sing?', text());

  await begin('One two three.\n\nThe rest.', 5);
  await press();
  check('in a word: after the word, and only what is before it is sent', asked()[0] === 'One two' && text() === 'One two Sentence 1. three.\n\nThe rest.', [asked(), text()]);
  await press();
  check('and on from there', text() === 'One two Sentence 1. Sentence 2. three.\n\nThe rest.', text());

  await begin('One two three.');
  at(4, 7);
  await press();
  check('selected text stays, and the sentence is after it', asked()[0] === 'One two' && text() === 'One two Sentence 1. three.', [asked(), text()]);

  let answer;
  await begin('Before. After.', 7);
  M().writing = new Promise((r) => { answer = r; });
  await press();
  await press();
  check('pressed again while it writes: nothing', asked().length === 1, asked());
  editor().dispatch({ changes: { from: text().length, insert: ' More.' } });
  answer(); await wait(500);
  check('what is after it may change meanwhile', text() === 'Before. Sentence 1. After. More.', text());

  await begin('Before.');
  M().writing = new Promise((r) => { answer = r; });
  const stops = M().writeStops ?? 0;
  await press();
  editor().dispatch({ changes: { from: 0, to: 6, insert: 'Changed' } });
  await wait(40);
  check('what is before it changed: it is given up', M().writeStops === stops + 1, M().writeStops);
  answer(); await wait(80);
  check('and nothing is put in', text() === 'Changed.', text());
  M().writing = null;
  await press();
  check('the next press begins from the text as it is', asked().at(-1) === 'Changed.', asked());

  await begin('Before.');
  M().writeFails = 'no model is set for new chats';
  await press();
  check('an error is shown, and the text is as it was', message().includes('no model is set') && text() === 'Before.', message());
  M().writeFails = null;
  await press();
  check('and it can be pressed again', text() === 'Before. Sentence 2.' && !message(), [text(), message()]);

  await begin('');
  await press();
  check('nothing to go on from: nothing is asked', asked().length === 0 && message().includes('Write something first'), message());

  await begin('Leaving.');
  M().writing = new Promise((r) => { answer = r; });
  await press();
  const before = M().writeStops;
  await escEsc();
  await wait(100);
  check('leaving the editor lets go of it', !editing() && M().writeStops === before + 1, M().writeStops);
  answer(); await wait(80);
  check('and the note is as it was left', M().notes.get('won').content === 'Leaving.' && !$('#note-view').textContent.includes('Sentence'), M().notes.get('won').content);
  M().writing = null;

  key(document.body, 'i');
  await wait(200);
  await begin('Why? After.', 4);
  M().writing = new Promise((r) => { answer = r; });
  await press(60);
  check('before the first word: a message', $('.modeline-toast').textContent === 'Writing…', $('.modeline-toast').textContent);
  const sent = ' It is because they are far apart, and the sea is dark.';
  M().writeSoFar(sent);
  await wait(50);
  const some = typed();
  check('what comes types itself, a part at a time', some.length > 0 && some.length < sent.length && sent.startsWith(some), some);
  await wait(900);
  check('until it has all been typed', typed() === sent, typed());
  check('the note is as it was until the sentence is whole', text() === 'Why? After.', text());
  // (drawn only while the page has the focus, which it may not have here)
  const caret = () => { const c = $('#note-edit .cm-cursor-primary'); c?.style.setProperty('display', 'block', 'important'); return c?.getBoundingClientRect(); };
  const span = $('#note-edit .write-on').getBoundingClientRect();
  check('the cursor is after what is typed', caret() && Math.abs(caret().left - span.right) < 4, [caret()?.left, caret()?.width, span.right]);
  M().writeSoFar(' It is because.');
  await wait(60);
  check('what comes shorter than before is shown as it is', typed() === ' It is because.', typed());
  answer(); await wait(300);
  check('then the sentence is in the note, once', text() === 'Why? Sentence 1. After.' && !typed(), [text(), typed()]);
  M().writing = null;

  await begin('One.');
  await press(10);
  key(editor().contentDOM, 'Shift', { shiftKey: true });
  check('a key while the last of it is typed puts it in at once', text() === 'One. Sentence 1.' && !typed(), [text(), typed()]);
  await press(10);
  await press(500);
  check('so pressing on does not wait for the typing', text() === 'One. Sentence 1. Sentence 2. Sentence 3.', text());

  await begin('Two.');
  M().writing = new Promise((r) => { answer = r; });
  await press(30);
  M().writeSoFar(' Half of');
  await wait(200);
  editor().dispatch({ changes: { from: 0, to: 3, insert: 'Three' } });
  await wait(40);
  check('given up: what was typed is gone', text() === 'Three.' && !typed(), [text(), typed()]);
  answer(); await wait(80);
  M().writing = null;
  await escEsc();
  return out;
}
