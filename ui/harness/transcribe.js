// A recording dropped on the page: where its player and its transcript go. The backend's transcript is made up by the fake.

import { $, M, command, editor, editing, escEsc, key, message, seed, title, wait } from './drive.js';

export async function runTranscribe() {
  const out = [];
  window.__checks = out;
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  await wait(300);

  // a recording dropped on the text being written: its player at once, the transcript under it later, the writing kept
  {
    if (editing()) await escEsc();
    const drop = (paths, position) => Promise.all((window.__listeners['tauri://drag-drop'] || []).map((f) => f({ payload: { paths, position } })));
    const onText = () => {
      const box = $('.cm-content').getBoundingClientRect();
      return { x: (box.left + 20) * devicePixelRatio, y: (box.top + 8) * devicePixelRatio };
    };
    seed('REC', 'Meeting', 'first line\n\nlast line');
    seed('REC2', 'Elsewhere', 'another note');
    M().delay.transcribe_recording = () => 400;
    await command('open Meeting');
    await wait(200);
    key(document.body, 'i');
    await wait(200);
    await drop(['/a/take.m4a'], onText());
    await wait(100);
    const tag = '<audio path="/a/take.m4a"/>';
    const early = editor().state.doc.toString();
    check('recording: the player goes in after the line dropped on, at once', early === `first line\n\n${tag}\n\nlast line`, early);
    editor().dispatch({ changes: { from: 0, insert: 'typed ' } });
    await wait(600);
    const late = editor().state.doc.toString();
    check('recording: then the transcript under it, with what was typed meanwhile', late === `typed first line\n\n${tag}\n\nWhat is said in /a/take.m4a.\n\nlast line`, late);

    // the note is locked again (read) before it is done: it still gets it, and is saved
    await drop(['/a/two.wav'], onText());
    await wait(50);
    await escEsc();
    await wait(800);
    check('recording: a note being read again by then gets it too, saved', !editing() && M().notes.get('REC').content.includes('What is said in /a/two.wav.'), M().notes.get('REC').content);

    // another note is on show by then: a note of its own
    key(document.body, 'i');
    await wait(200);
    await drop(['/a/three.mp3'], onText());
    await wait(50);
    await escEsc();
    await command('open Elsewhere');
    await wait(900);
    check('recording: if the note was left, the transcript is a note of its own and the one on show is untouched',
      title() === 'Elsewhere' && M().notes.get('REC2').content === 'another note' && M().notes.get('heard-/a/three.mp3')?.content === 'What is said in /a/three.mp3.', { title: title(), msg: message() });
    delete M().delay.transcribe_recording;

    // dropped on a note being read: imported, and opened
    await drop(['/a/four.flac'], { x: 5, y: 5 });
    await wait(400);
    check('recording: dropped on a note being read, it is a note that is opened', title() === 'Heard /a/four.flac', { title: title(), msg: message() });
  }

  return out;
}
