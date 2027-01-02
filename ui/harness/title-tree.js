// Exercise the real sidebar, stage, draft and save flows against the in-memory backend.
import { $, $$, M, seed, panel, command, wait, key, emit, title, editing, setDoc, escEsc } from './drive.js';
import { createNotesPanel } from '../notes-panel.js';

export async function runTitleTreeChecks() {
  const out = [];
  const check = (name, ok, detail = '') => out.push([name, Boolean(ok), detail]);
  await wait(300);
  seed('under', 'Underlying', 'Keep this content');
  const titles = ['UI Complaints', 'Memory Issues', 'Marketing Goals'];
  titles.forEach((t, i) => {
    seed(`child${i}`, `Projects/Coqui/${t}`, `Body ${i}`);
    M().notes.get(`child${i}`).modified = `2026-12-0${i + 1}`;
  });
  await command('open Underlying');
  await wait(150);
  panel('notes');
  await wait(150);
  const filter = () => $('[aria-label="Filter notes by title"]');
  const delimiter = () => $('fieldset.notes-delimiters');
  const links = () => $$('.notes-pane:not([hidden]) .notes-panel-body a[data-prefix]');
  const link = (prefix) => links().find((a) => a.dataset.prefix === `title:${prefix}`);
  const input = async (value) => {
    filter().focus();
    filter().value = value;
    filter().dispatchEvent(new Event('input', { bubbles: true }));
    await wait(60);
  };
  // a toggle for each mark: pressing one splits the titles there, and pressing the one that is on gives the flat list
  const toggles = () => [...delimiter().querySelectorAll('button.notes-delimiter')];
  const select = async (value) => {
    const on = toggles().find((b) => b.getAttribute('aria-pressed') === 'true');
    if (value === '') on?.click();
    else if (on?.dataset.delimiter !== value) toggles().find((b) => b.dataset.delimiter === value).click();
    await wait(60);
  };
  const refresh = async () => { await emit('session:notes-changed'); await wait(180); };
  const indexLinks = () => $$('#stage-view .title-index a').map((a) => a.textContent);
  const writes = () => M().calls.filter(([c]) => c === 'save_note').length;
  const initialWrites = writes();

  const pressed = () => toggles().filter((b) => b.getAttribute('aria-pressed') === 'true').map((b) => b.dataset.delimiter).join();
  const keptState = () => JSON.parse([...M().ui].find(([k]) => k.endsWith('\0coqui.sidebar'))?.[1] ?? 'null');
  check('a tree split at / is the default', Boolean($('.title-tree')) && pressed() === '/' && !$('[aria-label="Search mode"]'), pressed());
  await select('');
  check('pressing / gives the flat list, and it is kept as picked', !$('.title-tree') && pressed() === '' && keptState()?.notesFlat === true);
  check('the delimiters are toggles in a Title group below the filter, none on once / is let go', delimiter().querySelector('legend')?.textContent === 'Title' && delimiter().getBoundingClientRect().top >= filter().getBoundingClientRect().bottom && toggles().map((b) => b.textContent).join(' ') === '/ \\ - :' && !delimiter().querySelector('input') && toggles().every((b) => b.getAttribute('aria-pressed') === 'false'), toggles().map((b) => `${b.textContent}:${b.getAttribute('aria-pressed')}`));
  const rowStyle = getComputedStyle(delimiter());
  const tops = new Set(toggles().map((t) => Math.round(t.getBoundingClientRect().top)));
  check('the toggles are one flex row, its own children', rowStyle.display === 'flex' && rowStyle.flexDirection === 'row' && toggles().every((t) => t.parentElement === delimiter()) && tops.size === 1, { display: rowStyle.display, direction: rowStyle.flexDirection, tops: [...tops] });
  await input('Complaints');
  check('flat filtering returns the matching note', links().length === 1 && links()[0].textContent === 'Projects/Coqui/UI Complaints');
  await select('/');
  check('delimiter projects matching results and implicit ancestors', links().map((a) => a.textContent).join('|') === 'Projects|Coqui|UI Complaints');
  const parentBox = link('Projects').getBoundingClientRect();
  const childBox = link('Projects/Coqui').getBoundingClientRect();
  check('tree children sit below and indented from their parent', childBox.top > parentBox.top && childBox.left > parentBox.left);
  link('Projects/Coqui').click();
  check('implicit label opens the generated child index', indexLinks().join() === 'UI Complaints');
  await input('');
  check('clearing text keeps hierarchy and refreshes the index', Boolean($('.title-tree')) && indexLinks().join('|') === 'Marketing Goals|Memory Issues|UI Complaints');
  check('query refresh keeps focus in its input', document.activeElement === filter());
  $('.notes-pane:not([hidden]) [title^="Descending"], .notes-pane:not([hidden]) [title^="Ascending"]').click();
  await wait(100);
  check('ascending reverses the child index order', indexLinks().join('|') === 'UI Complaints|Memory Issues|Marketing Goals');
  $('.notes-pane:not([hidden]) [title^="Descending"], .notes-pane:not([hidden]) [title^="Ascending"]').click();
  await wait(100);
  const coqui = link('Projects/Coqui');
  const fold = coqui.closest('li').querySelector(':scope > button');
  fold.click();
  check('disclosure collapses without replacing the index', fold.getAttribute('aria-expanded') === 'false' && indexLinks().length === 3);
  coqui.focus();
  key(coqui, 'ArrowRight');
  check('keyboard expands the branch', fold.getAttribute('aria-expanded') === 'true');
  key(coqui, 'ArrowRight');
  check('keyboard moves into the branch', document.activeElement.dataset.id === 'child2');
  await select('');
  check('removing delimiter restores the underlying note', $('#stage-view').hidden && !$('#note-view').hidden && title() === 'Underlying');
  check('browsing and changing controls never saves generated content', writes() === initialWrites && ![...M().notes.values()].some((n) => n.title === 'Projects/Coqui'));

  await select('/');
  await input('Complaints');
  seed('parent', 'Projects/Coqui', 'Authored overview');
  await refresh();
  check('a nonmatching real ancestor resolves by full title', link('Projects/Coqui').dataset.id === 'parent');
  link('Projects/Coqui').click();
  await wait(150);
  check('real parent opens its authored content', title() === 'Projects/Coqui' && $('#note-view').textContent.includes('Authored overview'));
  await input('');
  await select('');
  check('projection changes do not dismiss a real note', title() === 'Projects/Coqui' && $('#stage-view').hidden);

  M().notes.delete('parent');
  await command('open Underlying');
  await refresh();
  await select('/');
  link('Projects/Coqui').click();
  M().notes.get('child0').title = 'Projects/Coqui/Renamed';
  M().notes.delete('child1');
  await refresh();
  check('rename and deletion update the open index', indexLinks().join('|') === 'Marketing Goals|Renamed');
  await input('nothing matches');
  check('a vanished prefix dismisses its generated view', $('#stage-view').hidden);
  await input('');
  link('Projects/Coqui').click();
  $('#stage-view .title-index button').click();
  await wait(150);
  check('Create note starts an unsaved draft at the exact prefix', editing() && title() === 'Projects/Coqui' && ![...M().notes.values()].some((n) => n.title === 'Projects/Coqui'));
  link('Underlying').click();
  await wait(150);
  check('leaving an untouched parent draft creates no saved note', title() === 'Underlying' && ![...M().notes.values()].some((n) => n.title === 'Projects/Coqui'));
  link('Projects/Coqui').click();
  $('#stage-view .title-index button').click();
  await wait(150);
  setDoc('An authored overview');
  await escEsc();
  await refresh();
  check('explicit save creates a real parent and replaces its implicit node', [...M().notes.values()].some((n) => n.title === 'Projects/Coqui' && n.content === 'An authored overview') && Boolean(link('Projects/Coqui')?.dataset.id));

  await select('');
  seed('odd', '/Leading//Trailing/', 'Literal title');
  seed('locked', 'Secret/Hidden/Title', 'Secret content');
  M().notes.get('locked').sealed = { password: 'x', open: false };
  await refresh();
  await select('/');
  check('locked title does not create revealing ancestor groups', !link('Secret') && !link('Secret/Hidden') && Boolean(links().find((a) => a.dataset.id === 'locked')?.querySelector('.locked-mask')));
  check('empty segments preserve the exact saved target', link('/Leading//Trailing/')?.dataset.id === 'odd');
  check('delimiter choice is persisted', JSON.parse([...M().ui].find(([k]) => k.endsWith('\0coqui.sidebar'))?.[1] ?? 'null')?.notesDelimiter === '/');

  // Two refreshes in a row: an old backend answer must never replace a newer projection.
  const pending = [];
  let closed = 0;
  const host = document.createElement('div');
  const stageHost = document.createElement('div');
  document.body.append(host, stageHost);
  const isolated = createNotesPanel({
    call: (name) => name === 'notes_panel_list' ? new Promise((resolve) => pending.push(resolve)) : Promise.resolve([]),
    state: { notesDelimiter: '/' }, save: () => {}, getCurrentId: () => null,
    showMain: (content) => { stageHost.replaceChildren(content); return content; },
    closeMain: () => { closed++; stageHost.replaceChildren(); },
    onOpen: (id) => stageHost.replaceChildren(document.createTextNode(`Opened ${id}`)),
  });
  host.append(isolated.root);
  const older = isolated.refresh();
  await wait(0);
  const newer = isolated.refresh();
  await wait(0);
  const summary = (id, name) => ({ id, title: name, label: name, modified: '2026-12-01' });
  // refreshes are coalesced: the second waits for the first, so the newer answer is always the last one drawn
  pending[0]([summary('old', 'Stale/Child')]);
  await wait(0);
  pending[1]([summary('new', 'Current/Child')]);
  await Promise.all([older, newer]);
  check('late refresh cannot replace newer results', host.textContent.includes('Current') && !host.textContent.includes('Stale'));
  const branch = host.querySelector('.toc-fold');
  branch.click();
  branch.focus();
  const same = isolated.refresh();
  await wait(0);
  pending[2]([summary('new', 'Current/Child')]);
  await same;
  check('refresh preserves branch expansion and keyboard focus', host.querySelector('li.folded') && document.activeElement === host.querySelector('.toc-fold'));
  host.querySelector('a[data-prefix="title:Current"]').click();
  const promoted = isolated.refresh();
  await wait(0);
  pending[3]([summary('new', 'Current/Child'), summary('parent', 'Current')]);
  await promoted;
  check('a parent created externally replaces the open virtual index', stageHost.textContent === 'Opened parent');
  // Return to an implicit parent before replacing its stage with unrelated content.
  const implicit = isolated.refresh();
  await wait(0);
  pending[4]([summary('new', 'Current/Child')]);
  await implicit;
  host.querySelector('a[data-prefix="title:Current"]').click();
  stageHost.replaceChildren(document.createTextNode('Another stage page'));
  const flat = [...host.querySelectorAll('fieldset.notes-delimiters button.notes-delimiter')].find((b) => b.getAttribute('aria-pressed') === 'true');
  flat.click();
  check('query changes do not dismiss unrelated stage content', closed === 0 && stageHost.textContent === 'Another stage page');
  host.remove();
  stageHost.remove();

  // New Tagged Note: with the titles a tree, the new note is under the one it is tagged with
  seed('ABC', 'A/B/C', 'the parent');
  const tagged = async (from = 'A/B/C') => {
    await command(`open ${from}`);
    await wait(200);
    const at = { bubbles: true, cancelable: true, clientX: 420, clientY: 60 };
    $('#note-view .note-body').dispatchEvent(new MouseEvent('contextmenu', at));
    await wait(50);
    $$('.context-menu > button').find((b) => b.textContent.trim() === 'New Tagged Note').click();
    await wait(300);
  };
  const box = () => $('input[name=title]');
  const type = async (value) => {
    box().value = value;
    box().dispatchEvent(new Event('input', { bubbles: true }));
    await wait(30);
  };
  const byTitle = (t) => [...M().notes.values()].find((n) => n.title === t);
  const caption = (n) => n?.fields.find((f) => f.name === 'caption')?.text;
  await select('/');
  await tagged();
  check('new tagged note: its title starts as the path, the cursor after it', editing() && title() === 'A/B/C/' && document.activeElement === box() && box().selectionStart === 6 && box().selectionEnd === 6, title());
  check('new tagged note: and the text is ready to be written in', $('#modeline').textContent.includes('INSERT'), $('#modeline').textContent);
  const count = M().notes.size;
  await escEsc();
  await wait(300);
  check('new tagged note: left as it was started, it is not kept', M().notes.size === count && title() === 'A/B/C', { size: M().notes.size, count, title: title() });
  await tagged();
  await type('A/B/C/D');
  await escEsc();
  await wait(400);
  check('new tagged note: tagged, and its caption is the last part', byTitle('A/B/C/D')?.tags.join() === 'A/B/C' && caption(byTitle('A/B/C/D')) === 'D', byTitle('A/B/C/D'));
  await command('edit A/B/C/D');
  await wait(300);
  await type('A/B/C/E');
  await escEsc();
  await wait(400);
  check('new tagged note: the caption follows a rename', caption(byTitle('A/B/C/E')) === 'E', byTitle('A/B/C/E'));
  seed('OWN', 'A/B/C/G', 'x');
  M().notes.get('OWN').fields = [{ name: 'caption', text: 'Mine' }];
  await command('edit A/B/C/G');
  await wait(300);
  await type('A/B/C/F');
  await escEsc();
  await wait(400);
  check('new tagged note: a caption of its own stays', caption(byTitle('A/B/C/F')) === 'Mine', byTitle('A/B/C/F'));
  await tagged();
  setDoc('words');
  await escEsc();
  await wait(400);
  check('new tagged note: written in with no name, it is a Note under the path', byTitle('A/B/C/Note')?.content === 'words', [...M().notes.values()].map((n) => n.title));
  // three new notes, each titled as New Note gives it: none has anything to do with the titles of the others
  const started = () => [...M().notes.values()].map((n) => n.title).filter((t) => /^N\b/.test(t)).sort().join();
  for (const t of ['N', 'N/C', 'N/B/B1']) {
    await emit('new-note');
    await wait(300);
    await type(t);
    setDoc(`text of ${t}`);
  }
  await escEsc();
  await wait(400);
  check('new notes: N, N/C and N/B/B1 keep their titles', started() === 'N,N/B/B1,N/C', started());
  const iconAt = (prefix) => link(prefix).closest('li').querySelector(':scope > .ph').getBoundingClientRect().left;
  check('a leaf is in line with the branches beside it', Math.abs(iconAt('N/C') - iconAt('N/B')) < 1, `leaf ${iconAt('N/C')}, branch ${iconAt('N/B')}`);
  // the note left takes long to save: what is typed meanwhile is not put in it
  await command('edit N');
  await wait(300);
  setDoc('more text');
  M().delay.save_note = () => 500;
  await emit('new-note');
  await wait(50);
  box().focus();
  check('new note: nothing is typed in the note being left while it is saved', document.activeElement !== box() && title() === 'N', title());
  await wait(900);
  delete M().delay.save_note;
  box().focus();
  check('new note: and the new one is typed in when it comes', document.activeElement === box() && title() === '', title());
  await type('N/D');
  await escEsc();
  await wait(400);
  check('new notes: the one left kept its title', started() === 'N,N/B/B1,N/C,N/D', started());
  // one that cannot be saved stays, and can still be written in
  await command('edit N');
  await wait(300);
  setDoc('even more text');
  M().fail.save_note = 'disk full';
  await emit('new-note');
  await wait(300);
  delete M().fail.save_note;
  box().focus();
  check('new note: when the one left cannot be saved it stays, and can be written in', title() === 'N' && document.activeElement === box(), title());
  await escEsc();
  await wait(300);
  // a note renamed to a title under its own takes none of its children there: they are its siblings now
  const family = () => [...M().notes.values()].map((n) => n.title).filter((t) => /^[RS]\b/.test(t)).sort().join();
  const rename = async (from, to) => {
    await command(`edit ${from}`);
    await wait(300);
    await type(to);
    await escEsc();
    await wait(400);
  };
  seed('R', 'R', 'the parent');
  seed('RC', 'R/C', 'a child');
  await rename('R', 'R/B');
  check('rename: R to R/B leaves R/C where it is', family() === 'R/B,R/C', family());
  seed('R2', 'R', 'the parent again');
  await command('open R');
  await wait(200);
  await command('w "R/D"');
  await wait(400);
  check('rename: and so does :w "R/D"', family() === 'R/B,R/C,R/D', family());
  seed('R3', 'R', 'the parent once more');
  await rename('R', 'S');
  check('rename: R to S still takes its children along', family() === 'S,S/B,S/C,S/D', family());
  await select('');
  await tagged();
  check('new tagged note: with a flat list, no title', editing() && title() === '', title());
  await type('Loose');
  await escEsc();
  await wait(400);
  check('new tagged note: and no caption', byTitle('Loose')?.tags.join() === 'A/B/C' && caption(byTitle('Loose')) === undefined, byTitle('Loose'));
  return out;
}
