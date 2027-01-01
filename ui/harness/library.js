// BibTeX and .nbib entries brought into the Library: pasted, by the button, chosen as a file, and dropped.

import { $, $$, M, click, editing, escEsc, key, panel, seed, wait } from './drive.js';

export async function runLibrary() {
  const out = [];
  window.__checks = out;
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  // the note's own title: the Library's form has a `title` box too
  const title = () => $$('input[name=title]').find((i) => !i.closest('.library-add-body')).value;
  const paste = (target, text) => {
    const ev = new Event('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(ev, 'clipboardData', { value: { items: [], files: [], getData: (t) => (t === 'text/plain' ? text : '') } });
    target.dispatchEvent(ev);
    return ev.defaultPrevented;
  };
  const drop = (paths, position) => Promise.all((window.__listeners['tauri://drag-drop'] || []).map((f) => f({ payload: { paths, position } })));
  const calls = (name) => M().calls.filter(([c]) => c === name).length;
  const said = () => $('.library-said').textContent;
  const err = () => $('.library-add-body .library-error').textContent;

  await wait(300);
  if (editing()) await escEsc();
  const entry = '@article{soup2003, title={Soup}}';
  check('library: an entry pasted with the panel not on show is left alone', !paste(document.body, entry) && !calls('import_references'), M().calls.slice(-3));

  M().withLibrary = true;
  for (const f of window.__listeners['coqui:event'] || []) f({ payload: { topic: 'vault', payload: {} } }); // the rail is drawn again
  await wait(300);
  panel('library');
  await wait(300);
  if (!$('.library-drop')) {
    check('library: the panel opens', false, { rail: $('.rail')?.textContent, listeners: Object.keys(window.__listeners) });
    return out;
  }

  check('library: one pasted entry is added and opened', paste(document.body, `% from a page\n${entry}`) && (await wait(250), title() === 'soup2003'), { title: title(), err: err() });
  check('library: text that is no entry is left alone', !paste(document.body, 'see @soup{ or me@example.org') && calls('import_references') === 1, calls('import_references'));
  const field = $('#library-field-title');
  check('library: a title pasted in the form is the form\'s', !paste(field, 'On Soup'), '');
  check('library: a whole entry pasted in the form is added', paste(field, '@book{a2001, title={A}}') && (await wait(250), title() === 'a2001'), title());

  seed('LIB', 'Draft', 'words');
  key(document.body, 'i');
  await wait(200);
  const text = $('#note-edit .cm-content');
  const before = calls('import_references');
  paste(text, entry);
  check('library: an entry pasted in the text being written is that text', editing() && calls('import_references') === before, { editing: editing() });
  await escEsc();

  M().clipboard = '@book{b1, t={B}}\n@book{b2, t={B}}\n@book{a2001, t={A}}\n@book{}';
  await click($('.library-paste'), 250);
  check('library: the button takes what is on the clipboard, and says what it did', said() === 'Added 2, 1 already in the Library.' && /no title/.test(err()), { said: said(), err: err() });
  M().clipboard = null;
  await click($('.library-paste'), 100);
  check('library: an empty clipboard is said', /no text/.test(err()) && !said(), { said: said(), err: err() });
  M().clipboard = 'words';
  await click($('.library-paste'), 150);
  check('library: a clipboard with no entry is said', /no BibTeX/.test(err()) && !$('.library-drop.working'), err());

  M().files = { '/a/refs.bib': '@book{c1, t={C}}', '/a/more.nbib': '@book{d1, t={D}}\n@book{d2, t={D}}' };
  M().pick = '/a/refs.bib';
  await click($('.library-drop'), 250);
  check('library: a chosen .bib is added and opened', title() === 'c1' && !err(), { title: title(), err: err() });
  const box = $('.library-drop').getBoundingClientRect();
  await drop(['/a/more.nbib'], { x: (box.left + 5) * devicePixelRatio, y: (box.top + 5) * devicePixelRatio });
  await wait(250);
  check('library: a .nbib dropped on the zone is added once', said() === 'Added 2.' && calls('import_reference_file') === 2, { said: said(), calls: calls('import_reference_file') });

  M().files['/a/else.bib'] = '@book{e1, t={E}}\n@book{e2, t={E}}';
  await drop(['/a/else.bib'], { x: (innerWidth - 20) * devicePixelRatio, y: innerHeight / 2 * devicePixelRatio });
  await wait(400);
  check('library: a .bib dropped elsewhere goes to the Library, and its first is opened', title() === 'e1' && $$('p[role=alert]').some((p) => /Imported 2/.test(p.textContent)), { title: title(), said: $$('p[role=alert]').map((p) => p.textContent) });
  return out;
}
