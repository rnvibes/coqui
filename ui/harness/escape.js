// Backing out with Esc: Esc Esc only ever leaves the editor, for the view of the note being written. A new note nothing
// was written in is not kept: it backs out to the note that was on show before. In the view, Esc does nothing.
import { $, M, byTitleIn, command, emit, escEsc, editing, key, seed, setTitle, title, wait } from './drive.js';

export async function runEscapeChecks() {
  const out = [];
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  const viewEsc = async (n = 2) => {
    for (let i = 0; i < n; i++) key(document.body, 'Escape');
    await wait(200);
  };
  const shown = () => ({ title: title(), editing: editing(), text: $('#note-view').textContent.slice(0, 80) });
  await wait(300);
  if (editing()) await escEsc();
  seed('esc-a', 'Alpha', 'the alpha text');
  await command('open Alpha');
  await wait(200);

  key(document.body, 'i');
  await wait(150);
  await escEsc();
  check('Esc Esc in the editor: the view of the same note', !editing() && title() === 'Alpha' && $('#note-view').textContent.includes('alpha text'), shown());

  await viewEsc(2);
  check('Esc Esc in the view: nothing, the note stays on show', !editing() && title() === 'Alpha' && $('#note-view').textContent.includes('alpha text'), shown());
  await viewEsc(6);
  check('Esc pressed over and over in the view: still the same note, no new one', !editing() && title() === 'Alpha', shown());

  const before = M().notes.size;
  await emit('new-note');
  await wait(150);
  check('a new note opens in the editor', editing() && title() === '', shown());
  await escEsc();
  check('Esc Esc on a new note nothing was written in: back to the view of the note before', !editing() && title() === 'Alpha' && $('#note-view').textContent.includes('alpha text'), shown());
  check('and the empty note is not kept', M().notes.size === before, M().notes.size - before);

  await emit('new-note');
  await wait(150);
  setTitle('Beta');
  await escEsc();
  check('Esc Esc on a new note with a title: it is saved, and its view is shown', !editing() && title() === 'Beta' && Boolean(byTitleIn('Beta')), shown());

  key(document.body, 'i');
  await wait(150);
  for (let i = 0; i < 3; i++) await escEsc();
  await viewEsc(4);
  check('Esc pressed over and over from the editor: backs out to the view of the note written, and stops', !editing() && title() === 'Beta', shown());
  return out;
}
