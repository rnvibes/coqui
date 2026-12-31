// The window lands on today's journal, and turns to the next day's when the day does (note.js `land`). Run it as
// `?suite=landing&landing=journal`: the other suites start from a blank note.
import { EditorView } from '@codemirror/view';
import { $, $$, M, byTitleIn, key, seed, command, title, wait, editing, escEsc } from './drive.js';

const RealDate = Date;
let shift = 0; // how far the clock of the page is ahead of the real one
window.Date = class extends RealDate {
  constructor(...args) {
    if (args.length) super(...args);
    else super(RealDate.now() + shift);
  }
  static now() {
    return RealDate.now() + shift;
  }
};
const dayOf = (d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
const titleOf = (day) => day.replaceAll('-', '/');
const today = () => dayOf(new Date());

/** The next day comes (the mock's today with it), and the window is shown again, which is when the page looks. */
async function nextDay() {
  shift += 24 * 3600 * 1000;
  M().today = today();
  document.dispatchEvent(new Event('visibilitychange'));
  await wait(250);
}

export async function runLandingChecks() {
  const out = [];
  window.__checks = out; // read as it goes, when a step never finishes
  const check = (name, ok, detail = '') => out.push([name, Boolean(ok), ok ? '' : JSON.stringify(detail)]);
  await wait(500);
  const first = today();
  const box = () => $('#note-view [data-log-note] .cm-content');
  const setEntry = (text) => { const view = EditorView.findFromDOM(box()); view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } }); };
  check('landing: the window opens on today’s journal, with its log box, not saved yet', title() === titleOf(first) && box() && !byTitleIn(titleOf(first)), { title: title(), day: first });

  await nextDay();
  const second = today();
  check('landing: the day turns, and the window with it: the day nobody wrote in leaves nothing behind', title() === titleOf(second) && !byTitleIn(titleOf(first)), { title: title(), notes: [...M().notes.values()].map((n) => n.title) });

  setEntry('coffee');
  key(box(), 'Enter');
  await wait(250);
  check('landing: an entry logged saves the day', byTitleIn(titleOf(second))?.fields.some((f) => f.text === 'coffee'), byTitleIn(titleOf(second)));

  setEntry('half-typed');
  await nextDay();
  check('landing: something typed in the log box keeps the window on its day', title() === titleOf(second), title());
  setEntry('');

  key(document.body, 'i');
  await wait(200);
  document.dispatchEvent(new Event('visibilitychange'));
  await wait(250);
  check('landing: and so does writing in the note', editing() && title() === titleOf(second), { editing: editing(), title: title() });
  await escEsc();
  document.dispatchEvent(new Event('visibilitychange'));
  await wait(250);
  const third = today();
  check('landing: back to reading, it turns; the day written in is kept', title() === titleOf(third) && !!byTitleIn(titleOf(second)) && !byTitleIn(titleOf(third)), { title: title(), third });

  seed('elsewhere', 'Elsewhere', 'something else');
  await command('open Elsewhere');
  await wait(200);
  const back = async (label) => {
    $('#note-view .note-body').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 40 }));
    await wait(50);
    $$('.context-menu > button').find((b) => b.textContent.trim() === label).click();
    await wait(250);
  };
  await back('Back');
  check('landing: Back goes to a day nothing is written in yet, and still leaves no note of it', title() === titleOf(third) && !byTitleIn(titleOf(third)), title());
  await back('Forward');
  check('landing: and Forward leaves it again', title() === 'Elsewhere', title());
  await nextDay();
  check('landing: a window taken to another note stays there when the day turns', title() === 'Elsewhere', title());

  await command('journal');
  await wait(200);
  await nextDay();
  check('landing: :journal is not the landing, so the day shown by it does not turn either', title() !== titleOf(today()), title());
  return out;
}
