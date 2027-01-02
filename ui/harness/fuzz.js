// A fuzzer for the page: a seeded run of random things a person might do (new note, type, retitle, tag, save, open,
// delete, extract, switch tabs, press toolbar buttons), with the fake backend sometimes slow or failing. After each one the
// page must still make sense: one of View and Edit shown, the sidebar listing what is saved, no stray dialog, no
// uncaught error, and what is on screen as a saved note is the one in the backend.
//
//   ?suite=fuzz&seed=7&steps=80        the same seed and steps make the same run, so a failure can be replayed

import { $, $$, M, button, panel, editing, editor, emit, escEsc, key, seed as seedNote, setDoc, setTitle, wait } from './drive.js';

const PIECES = ['word ', '**bold** ', '_it_ ', '\n\n', '# Head\n', '* [ ] task\n', '[[Alpha]] ', '<link to="Beta"/> ', '&darr; ', 'x -> y ', '`code` ', '<view note="Alpha"/>\n\n', '| a | b |\n|---|---|\n', '<script>(+ 1 2)</script>\n', '<image path="/pics/f.png" alt="f"/> ', '<image path="/pics/g.png"/>\n\n', 'é😀 '];
const TITLES = ['Alpha', 'Beta', 'Gamma', 'a b', 'Dune', ''];
const TAGS = ['x', 'y', 'anime'];

function rng(seed) {
  let s = (seed * 2654435761) >>> 0 || 1;
  const next = () => {
    s ^= s << 13;
    s >>>= 0;
    s ^= s >>> 17;
    s ^= s << 5;
    s >>>= 0;
    return s;
  };
  return { below: (n) => next() % n, pick: (a) => a[next() % a.length], chance: (p) => next() % 1000 < p * 1000 };
}

const labels = () => [...M().notes.values()].map((n) => n.title.trim() || `Untitled (${n.id.slice(0, 8)})`).sort();
const sidebar = () => $$('.notes-list-aside li').map((li) => li.textContent.trim()).sort();

/** What is wrong with the page now, as a list of sentences; empty when it makes sense. */
function problems(errors) {
  const out = [];
  if (errors.length) out.push(`uncaught: ${errors.join(' | ')}`);
  if ($('.full-screen-error')) return [...out, `the whole window is the error: ${$('.full-screen-error').textContent}`];
  const view = $('#note-view');
  const edit = $('#note-edit');
  if (!view || !edit) return [...out, 'the page is gone'];
  // a file on the stage covers the note, view and editor both (ui/stage.js), and gives back the one it covered when it goes
  const stage = $('#stage-view');
  const shown = [['View', view], ['Edit', edit], ['Stage', stage]].filter(([, e]) => e && !e.hidden).map(([n]) => n);
  if (shown.length !== 1) out.push(`${shown.length ? shown.join(' and ') : 'nothing'} shown: exactly one of View, Edit and the stage should be`);
  const dialog = $('dialog');
  if (dialog && dialog.open && !dialog.querySelector('form')) out.push('a dialog is open with nothing in it');
  const titles = [...M().notes.values()].map((n) => n.title).filter(Boolean);
  if (new Set(titles).size !== titles.length) out.push(`two saved notes share a title: ${titles}`);
  // only the open panel is drawn, so the list is checked while the Notes panel is open
  if ($('.notes-list-aside') && JSON.stringify(sidebar()) !== JSON.stringify(labels())) out.push(`the sidebar ${JSON.stringify(sidebar())} is not what is saved ${JSON.stringify(labels())}`);
  // in View, the note on show is a saved one (or a blank one that was never worth saving)
  if (view && !view.hidden) {
    const shown = $('input[name=title]').value.trim();
    if (shown && ![...M().notes.values()].some((n) => n.title === shown)) out.push(`View shows "${shown}", which is not saved`);
  }
  return out;
}

export async function runFuzz(seed, steps) {
  const r = rng(seed);
  const errors = [];
  window.addEventListener('error', (e) => errors.push(String(e.message)));
  window.addEventListener('unhandledrejection', (e) => errors.push(String(e.reason)));
  seedNote('A', 'Alpha', 'alpha text');
  seedNote('B', 'Beta', 'beta [[Alpha]]');
  await wait(300);
  await emit('new-note'); // lists the seeded notes in the sidebar
  // the flat list, whose rows are whole titles: a tree's are the last part of one (the title-tree suite checks that)
  $('.notes-delimiter[aria-pressed="true"]')?.click();
  await wait(200);
  if (editing()) await escEsc();
  await wait(200);

  const trace = [];
  const inEdit = () => editing();
  const actions = [
    ['enter edit (i)', 3, async () => !inEdit() && key(document.body, 'i')],
    ['type', 6, async () => inEdit() && editor().dispatch({ changes: { from: editor().state.selection.main.head, insert: r.pick(PIECES) } })],
    ['retitle', 4, async () => inEdit() && setTitle(r.pick(TITLES))],
    ['add tag', 3, async () => {
      const input = $('input[placeholder="Press enter to confirm tag…"]');
      if (!inEdit() || !input) return;
      input.value = r.pick(TAGS);
      key(input, 'Enter');
    }],
    ['remove tag', 1, async () => inEdit() && $$('#note-edit button[title^="Remove"]')[0]?.click()],
    ['toolbar button', 3, async () => {
      const bar = $$('#note-edit button[aria-label]');
      if (!inEdit() || !bar.length) return;
      const len = editor().state.doc.length;
      const a = r.below(len + 1);
      editor().dispatch({ selection: { anchor: a, head: Math.min(len, a + r.below(8)) } });
      r.pick(bar).click();
    }],
    ['leave (Esc Esc)', 5, async () => inEdit() && (await escEsc())],
    ['new note', 2, async () => emit('new-note')],
    ['save menu', 1, async () => {
      await emit('save');
      await wait(60);
      $('dialog').open && button('Cancel')?.click();
    }],
    ['open a note from the sidebar', 4, async () => {
      panel('notes');
      await wait(60);
      const links = $$('.notes-list-aside a[data-id]');
      if (links.length) r.pick(links).click();
    }],
    ['open a note by name (:open)', 2, async () => {
      if (inEdit()) return;
      key(document.body, ':');
      await wait(30);
      const input = $$('#app > form input')[0];
      input.value = `open ${r.pick(TITLES)}`;
      input.form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    }],
    ['delete note', 1, async () => {
      emit('delete-note');
      await wait(80);
      if ($('dialog').open) (r.chance(0.7) ? button('Delete note') : button('Cancel'))?.click();
    }],
    ['switch the sidebar panel', 2, async () => panel(r.pick(['notes', 'files']))],
    ['click a file', 1, async () => {
      panel('files');
      await wait(60);
      $$('.file-explorer li > span')[r.below(5)]?.click();
      await wait(80);
      $('dialog').open && $('dialog button')?.click();
    }],
    ['write an image tag', 3, async () => inEdit() && editor().dispatch({ changes: { from: editor().state.selection.main.head, insert: `<image path="/pics/${r.pick(['f', 'g', 'h'])}.png" alt="x"/>\n\n` } })],
    ['keep an image in the vault', 5, async () => {
      if (inEdit()) return;
      const buttons = $$('#note-view button.import-image');
      if (buttons.length) r.pick(buttons).click();
    }],
    ['extract', 3, async () => {
      if (!inEdit()) return;
      const len = editor().state.doc.length;
      if (len < 2) return;
      const a = r.below(len - 1);
      editor().dispatch({ selection: { anchor: a, head: a + 1 + r.below(len - a - 1) } });
      button('Extract')?.click();
      await wait(120);
      if (!$('dialog').open) return;
      if (r.chance(0.25)) return void button('Cancel')?.click();
      const title = $('dialog input[name=title]');
      title.value = r.chance(0.8) ? `Cut ${r.below(5)}` : r.pick(TITLES);
      $('dialog button[type=submit]').click();
      await wait(150);
      if ($('dialog').open) button('Cancel')?.click(); // refused (no title, or one already used): back out
    }],
  ];
  const bag = actions.flatMap((a) => Array(a[1]).fill(a));

  const found = [];
  for (let step = 0; step < steps; step++) {
    const [name, , run] = r.pick(bag);
    const flaky = r.chance(0.12) ? r.pick([{ save_note: 'disk full' }, { render: 'render broke' }, { open_note: 'cannot open' }]) : {};
    M().fail = flaky;
    M().delay = r.chance(0.3) ? { open_note: () => r.below(120), render: () => r.below(120), save_note: () => r.below(80) } : {};
    trace.push(`${step}: ${name}${Object.keys(flaky).length ? ` [${Object.keys(flaky)[0]} fails]` : ''}`);
    try {
      await run();
    } catch (e) {
      found.push(`step ${step} (${name}) threw: ${e && e.stack ? e.stack.split('\n').slice(0, 3).join(' / ') : e}`);
    }
    await wait(250);
    M().fail = {};
    M().delay = {};
    await wait(60);
    for (const p of problems(errors)) found.push(`step ${step} (${name}): ${p}`);
    if (found.length) break;
  }

  // the end: leave the editor, and every saved note is a note the page can open
  if (!found.length) {
    if (editing()) await escEsc();
    await wait(200);
    for (const p of problems(errors)) found.push(`at the end: ${p}`);
  }
  return [
    [`fuzz seed ${seed}, ${trace.length} steps: ${found.length ? 'a problem' : 'the page made sense after every one'}`, !found.length, found.length ? `${found.join('\n')}\n   the run:\n   ${trace.slice(-14).join('\n   ')}\n   replay with ?suite=fuzz&seed=${seed}&steps=${steps}` : ''],
  ];
}
