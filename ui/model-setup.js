// The setup of a model, for someone who knows nothing of model files: a search of
// Hugging Face for what this computer can run, or a file they have. Teke does the choosing; this is the app's own screen of
// it, in the page's dialog. What it saves are the same notes an import makes.

import { el, icon } from './dom.js';

const SETTINGS = [
  ['context-window', 'Context window', 'How much of the chat it reads, in tokens'],
  ['max-tokens', 'Max tokens', 'The longest answer, in tokens'],
  ['temperature', 'Temperature', 'Higher is more varied'],
  ['top-p', 'Top p', ''],
  ['top-k', 'Top k', ''],
  ['min-p', 'Min p', ''],
  ['repeat-penalty', 'Repeat penalty', ''],
];

export const size = (bytes) => (bytes >= 1e12 ? `${(bytes / 1e12).toFixed(1)} TB` : bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`);

const count = (n) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${Math.round(n / 1e3)}K` : String(n));
const button = (text, props = {}) => el('button', text, { type: 'button', ...props });
const FILTERS = [{ name: 'GGUF model', extensions: ['gguf'] }];

/**
 * Show the setup in `dialogEl`. `done(note)` runs once a model is set; `skip()`, if given, is what "Not now" does.
 * Closing the dialog leaves a download going: opened again, the setup shows it.
 */
export async function openModelSetup(dialogEl, { call, pick, done, skip }) {
  const setup = await call('setup_state');
  if (dialogEl.open || !dialogEl.isConnected) return;
  const box = el('div', '', { className: 'model-setup' });
  const err = el('p', '', { role: 'alert', className: 'setup-error' });
  let screen = 0; // which screen is up: an answer for one that is gone is dropped
  let timer = null;

  function show(title, about, ...kids) {
    screen += 1;
    clearTimeout(timer);
    err.textContent = '';
    box.replaceChildren(el('h2', title), el('p', about, { className: 'setup-about' }), ...kids, err);
    return screen;
  }
  const foot = (...buttons) => {
    const row = el('div', '', { className: 'setup-foot' });
    row.append(...buttons);
    return row;
  };
  /** Run what a button does: one at a time, and a failure is said on the screen it was pressed on. */
  async function act(pressed, action) {
    if (pressed.disabled) return;
    const at = screen;
    pressed.disabled = true;
    err.textContent = '';
    try {
      await action(() => at === screen && dialogEl.open && box.isConnected);
    } catch (e) {
      if (at === screen) err.textContent = String(e);
    } finally {
      pressed.disabled = false;
    }
  }

  // ---- what there is ----
  const SEARCHES = [
    ['Popular', ''],
    ['Uncensored', 'uncensored'],
    ['Abliterated', 'abliterated'],
    ['Coding', 'coder'],
  ];
  const ORDERS = [
    ['downloads', 'Most downloaded'],
    ['likes', 'Most liked'],
    ['recent', 'Newest'],
  ];
  // what was searched for, kept for coming back to
  const words = el('input', '', { type: 'search', name: 'words', placeholder: 'Search Hugging Face', autocomplete: 'off', maxLength: 100 });
  const order = el('select', '', { name: 'order', ariaLabel: 'Order' });
  for (const [value, text] of ORDERS) order.append(el('option', text, { value }));
  const results = el('div', '', { className: 'setup-results' });
  results.setAttribute('role', 'status');
  let asked = 0; // the answer to an older search is dropped

  async function search(text) {
    words.value = text;
    const at = (asked += 1);
    results.replaceChildren(el('p', 'Searching…', { className: 'setup-fine' }));
    try {
      const found = await call('setup_search', { words: text, order: order.value });
      if (at === asked) paintFound(found);
    } catch (e) {
      if (at === asked) results.replaceChildren(el('p', String(e), { className: 'setup-error' }));
    }
  }

  function paintFound(found) {
    const cards = found.models.map((m) => {
      const best = m.choices[m.best];
      const card = button('', { className: 'setup-card' });
      card.dataset.repo = m.repo;
      const name = el('span', '', { className: 'setup-name' });
      name.append(el('strong', m.title));
      if (best.fit === 'tight') name.append(el('span', 'Barely fits', { className: 'setup-badge warn' }));
      if (m.projectors.length) name.append(el('span', 'Pictures', { className: 'setup-badge' }));
      card.append(name, el('span', `${m.author}, ${count(m.downloads)} downloads`, { className: 'setup-fine' }), el('span', [size(best.size), best.quantization, m.license].filter(Boolean).join(', '), { className: 'setup-fine' }));
      card.addEventListener('click', () => confirmDownload(m));
      return card;
    });
    const left = [
      [found.too_big, 'too big for this computer'],
      [found.unsupported, 'not for chat, or of a kind this app does not run'],
      [found.gated, 'asking for an account'],
      [found.unread, 'that could not be read'],
    ].filter(([n]) => n);
    const grid = el('div', '', { className: 'setup-cards' });
    grid.append(...cards);
    const note = left.length ? `Left out: ${left.map(([n, why]) => `${n} ${why}`).join('; ')}.` : '';
    results.replaceChildren(cards.length ? grid : el('p', 'Nothing was found that this computer can run.'), el('p', note, { className: 'setup-fine' }));
  }

  function choose() {
    const m = setup.machine;
    const machine = el('p', '', { className: 'setup-machine' });
    machine.append(icon('cpu'), el('span', `${[m.gpu, m.memory ? `${Math.round(m.memory / 2 ** 30)} GB of memory` : ''].filter(Boolean).join(', ')}. A model can use ${Math.round(m.budget / 2 ** 30)} GB${m.disk == null ? '' : `, and ${size(m.disk)} of disk is free`}.`));
    const form = el('form', '', { className: 'setup-search' });
    form.append(words, order, button('Search', { type: 'submit' }));
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      void search(words.value.trim());
    });
    order.onchange = () => asked && void search(words.value.trim());
    const ready = el('div', '', { className: 'setup-chips' });
    for (const [name, text] of SEARCHES) {
      const chip = button(name);
      chip.addEventListener('click', () => void search(text));
      ready.append(chip);
    }
    const own = button('', { className: 'setup-own' });
    own.append(icon('folder-open'), ' Use a file I have…');
    own.addEventListener('click', () =>
      act(own, async (still) => {
        const path = await pick({ title: 'Choose a model', multiple: false, filters: FILTERS });
        if (!path) return;
        const look = await call('setup_look', { path });
        if (still()) review(look, null);
      })
    );
    const later = button(skip ? 'Not now' : 'Close');
    later.addEventListener('click', () => {
      dialogEl.close();
      skip?.();
    });
    if (!asked) results.replaceChildren(el('p', 'Nothing is sent until you search, and then only the words. Only models this computer can run are shown.', { className: 'setup-fine' }));
    show('Set up a model', 'A chat is answered on this computer, by a model. A model is a large file: download one, or use one you have.', machine, form, ready, results, foot(own, later));
  }

  // ---- downloading ----
  function confirmDownload(model) {
    const which = el('select', '', { name: 'choice' });
    model.choices.forEach((c, i) => which.append(el('option', `${c.quantization || c.name}, ${size(c.size)}${i === model.best ? ' (suggested)' : ''}${c.fit === 'tight' ? ', barely fits' : ''}`, { value: c.name, title: c.name })));
    which.selectedIndex = model.best;
    const eyes = el('select', '', { name: 'projector' });
    eyes.append(el('option', 'No', { value: '' }));
    for (const p of model.projectors) eyes.append(el('option', `${p.path.split('/').pop()}, ${size(p.size)}`, { value: p.path }));
    if (model.projectors.length) eyes.selectedIndex = 1;
    const total = el('strong');
    const file = el('code');
    const paint = () => {
      const c = model.choices[which.selectedIndex];
      total.textContent = size(c.size + (model.projectors[eyes.selectedIndex - 1]?.size || 0));
      file.textContent = c.files.length > 1 ? `${c.name} and ${c.files.length - 1} more` : c.name;
    };
    which.addEventListener('change', paint);
    eyes.addEventListener('change', paint);
    paint();
    const where = el('code', setup.folder);
    const change = button('Change…');
    change.addEventListener('click', () =>
      act(change, async () => {
        const path = await pick({ title: 'Choose a folder', directory: true, multiple: false });
        if (path) where.textContent = setup.folder = path;
      })
    );
    const facts = el('dl', '', { className: 'setup-facts' });
    const fact = (name, ...value) => {
      const dd = el('dd');
      dd.append(...value);
      facts.append(el('dt', name), dd);
    };
    fact('From', `huggingface.co/${model.repo}`);
    fact('Licence', model.license || 'It does not say');
    fact('Version', which);
    if (model.projectors.length) fact('Pictures', eyes);
    fact('File', file);
    fact('To download', total);
    fact('Folder', where, ' ', change);
    const back = button('Back');
    back.addEventListener('click', choose);
    const go = button('Download', { className: 'setup-main' });
    go.addEventListener('click', () =>
      act(go, async (still) => {
        const download = await call('setup_download', { repo: model.repo, choice: which.value, projector: eyes.value || null, folder: where.textContent });
        if (still()) progress(download);
      })
    );
    show(model.title, `Published by ${model.author}. Coqui did not choose this model and has not checked what it says.`, facts, foot(back, go));
  }

  function progress(first) {
    const bar = el('progress', '', { max: 1, value: 0 });
    const said = el('p', '', { className: 'setup-fine' });
    const stop = button('Stop');
    stop.addEventListener('click', () => act(stop, () => call('setup_download_stop')));
    const hide = button('Hide');
    hide.addEventListener('click', () => dialogEl.close());
    const at = show(`Downloading ${first.title}`, 'You can hide this and go on writing. Run :model-setup to see it again.', bar, said, foot(stop, hide));
    const paint = (d) => {
      bar.value = d.total ? Math.min(1, d.done / d.total) : 0;
      said.textContent = `${size(d.done)} of ${size(d.total)}: ${d.doing}`;
    };
    const follow = async (d) => {
      if (at !== screen || !dialogEl.open || !box.isConnected) return;
      if (d.state === 'done') return downloaded(d).catch((e) => failed(d, String(e)));
      if (d.state === 'failed') return failed(d, d.error);
      if (d.state === 'stopped') return failed(d, '');
      paint(d);
      timer = setTimeout(() => call('setup_download_status').then(follow, (e) => (err.textContent = String(e))), 500);
    };
    void follow(first);
  }

  function failed(d, why) {
    const back = button('Choose another');
    back.addEventListener('click', () =>
      act(back, async (still) => {
        await call('setup_download_clear');
        if (still()) choose();
      })
    );
    const again = button(why ? 'Try again' : 'Go on', { className: 'setup-main' });
    again.addEventListener('click', () =>
      act(again, async (still) => {
        const download = await call('setup_download_resume');
        if (still()) progress(download);
      })
    );
    show(why ? `${d.title} was not downloaded` : `${d.title} is stopped`, 'What has come so far is kept, and it goes on from there.', foot(back, again));
    err.textContent = why;
  }

  async function downloaded(d) {
    const at = screen;
    const look = await call('setup_look', { path: d.path });
    // the projector it came with is its own: one that only has the same name is not offered
    look.projectors = d.projector_path ? [await call('setup_projector', { path: d.projector_path })] : [];
    if (at === screen && dialogEl.open) review(look, d);
  }

  // ---- what will be saved ----
  function review(look, download) {
    const eyes = el('fieldset', '', { className: 'setup-eyes' });
    eyes.append(el('legend', 'To look at pictures'));
    // as the radios stand: a path, or none
    const radio = (value, text, fine) => {
      const input = el('input', '', { type: 'radio', name: 'mmproj', value });
      const words = el('span', text);
      if (fine) words.append(el('span', fine, { className: 'setup-fine' }));
      const label = el('label');
      label.append(input, words);
      return { label, input };
    };
    const offerFile = (p, why) => {
      const r = radio(p.path, p.file, `${size(p.size)}${why}`);
      other.before(r.label);
      return r.input;
    };
    const none = radio('', look.mmproj ? 'As its note says' : 'No pictures', look.mmproj);
    const other = button('Another file…');
    other.addEventListener('click', () =>
      act(other, async (still) => {
        const path = await pick({ title: 'Choose a projector', multiple: false, filters: FILTERS });
        if (!path) return;
        const p = await call('setup_projector', { path });
        if (!still()) return;
        const there = [...eyes.querySelectorAll('input')].find((i) => i.value === p.path);
        (there || offerFile(p, '')).checked = true;
      })
    );
    eyes.append(none.label, other);
    const found = look.projectors.map((p) => offerFile(p, download ? ', downloaded with it' : `, says it is for ${p.name}`));
    // one that fits is proposed; of several, none is
    (found.length === 1 && !look.mmproj ? found[0] : none.input).checked = true;

    const advanced = el('details', '', { className: 'setup-advanced' });
    advanced.append(el('summary', 'Advanced'));
    const now = new Map(look.settings);
    const inputs = SETTINGS.map(([name, label, title]) => {
      const input = el('input', '', { type: 'text', name, value: now.get(name) || '', placeholder: 'default', title, autocomplete: 'off' });
      const row = el('label', '', { className: 'chat-setting' });
      row.append(el('span', label, { className: 'chat-setting-name' }), input);
      advanced.append(row);
      return input;
    });

    const back = button('Back');
    back.addEventListener('click', choose);
    const use = button('Use this model', { className: 'setup-main' });
    use.addEventListener('click', () =>
      act(use, async () => {
        const note = await call('setup_save', {
          path: look.path,
          mmproj: eyes.querySelector('input:checked')?.value || null,
          // only what was changed: the rest is as the file or the note has it
          settings: inputs.filter((i) => i.value.trim() !== (now.get(i.name) || '')).map((i) => [i.name, i.value]),
        });
        dialogEl.close();
        done(note);
      })
    );
    const file = el('p', '', { className: 'setup-file' });
    file.append(icon('cube'), el('span', look.path), el('span', size(look.size), { className: 'setup-fine' }));
    show(download ? download.title : look.title, 'New chats will use this model. It is kept as a note, where all of this can be changed.', file, eyes, advanced, foot(back, use));
  }

  // open first: a screen that follows a download does so while the dialog is open
  dialogEl.addEventListener('close', () => clearTimeout(timer), { once: true });
  dialogEl.replaceChildren(box);
  dialogEl.showModal();
  const d = setup.download;
  if (d.state === 'running') progress(d);
  else if (d.state === 'failed') failed(d, d.error);
  else if (d.state === 'stopped') failed(d, '');
  else choose();
  if (d.state === 'done') await downloaded(d).catch((e) => failed(d, String(e)));
}
