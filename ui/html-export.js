// Export as HTML: which notes, and what the page adds to what the backend draws of them (math, code colours, charts), so that
// the file needs nothing to show them. The backend chooses what may be in it and writes it: src-tauri/src/html_export.
import katex from 'katex';
import { el } from './dom.js';
import { sizeText } from './backups.js';
import { MATH_OPTIONS } from './math.js';

/** Files this big are slow to open and to send. */
const BIG = 50 * 1024 * 1024;

const GROUPS = [
  ['notes', 'Notes'],
  ['locked', 'Locked'],
  ['feeds', 'From the web'],
  ['chats', 'Chats'],
  ['repl', 'REPL logs'],
  ['code', 'Scheme and CSS'],
];

/** Attributes kept, of elements that are not a picture or an equation made here. The app's own (`data-...`) say where things are in the vault. */
const KEPT = new Set([
  'class', 'style', 'href', 'title', 'alt', 'id', 'colspan', 'rowspan', 'scope', 'start', 'reversed', 'type', 'value', 'checked', 'open',
  'hidden', 'role', 'width', 'height', 'max', 'min', 'datetime', 'lang', 'dir', 'disabled', 'data-image', 'data-tab-index',
  'data-tab-panel', 'data-task',
]);

const DROPPED = 'script, iframe, object, embed, link, meta, base, template';

/**
 * What a drawn note is in the file. `ids` is the id of each note that is there, by title; null leaves links by title, for
 * the file to find (a locked note's page is made before it is known what it will be exported with). `setters` are what set math, code
 * and charts, so that this can be tested without them. Gives its HTML, its text, its images and what there is to say of it.
 */
export async function pageOf(html, ids, setters) {
  // a document of its own: nothing in it loads or runs
  const root = new DOMParser().parseFromString(`<!doctype html><body>${html}`, 'text/html').body;
  const doc = root.ownerDocument;
  const make = (tag, text, className) => {
    const e = doc.createElement(tag);
    e.textContent = text;
    e.className = className;
    return e;
  };
  const said = [];
  for (const e of root.querySelectorAll('.error, .component-error, .ui-citation-error')) said.push(e.textContent.trim());
  for (const e of root.querySelectorAll(DROPPED)) e.remove();

  const own = new Set(); // what was made here, which is kept as it is
  for (const e of root.querySelectorAll('.math[data-math]')) {
    try {
      setters.math(e.dataset.math, e);
      for (const part of e.querySelectorAll('*')) own.add(part);
    } catch (why) {
      said.push(`math: ${why?.message || why}`);
    }
  }
  await setters.code(root);
  for (const e of root.querySelectorAll('.ui-chart[data-chart]')) {
    try {
      e.innerHTML = setters.chart(e);
      for (const part of e.querySelectorAll('*')) own.add(part);
    } catch (why) {
      e.textContent = 'This chart could not be drawn.';
      said.push(`chart: ${why?.message || why}`);
    }
  }

  const images = new Set();
  for (const e of root.querySelectorAll('img, audio, video, source, picture')) {
    if (own.has(e) || !e.isConnected) continue;
    if (e.localName === 'img' && e.dataset.image) {
      images.add(e.dataset.image);
      continue;
    }
    const name = e.dataset.file || e.getAttribute('alt') || e.getAttribute('src') || e.localName;
    const what = e.localName === 'img' ? 'image' : e.localName;
    said.push(e.dataset.file ? `${what} not in the vault, so not in the file: ${name}` : `${what} left out: ${name}`);
    e.replaceWith(make('span', `[${what}: ${name}]`, 'not-here'));
  }
  for (const a of ids ? root.querySelectorAll('a[data-target]') : []) {
    const id = ids.get(a.dataset.target);
    if (id !== undefined) {
      a.setAttribute('href', `#/${encodeURIComponent(id)}`);
      continue;
    }
    const span = make('span', '', 'not-here');
    span.append(...a.childNodes);
    a.replaceWith(span);
  }
  for (const a of root.querySelectorAll('a[href]')) {
    if (!/^(#|https?:|mailto:)/i.test(a.getAttribute('href'))) a.removeAttribute('href');
  }
  for (const e of root.querySelectorAll('input, select, textarea, button:not(.ui-tab-btn)')) e.setAttribute('disabled', '');
  for (const e of root.querySelectorAll('*')) {
    if (own.has(e)) continue;
    for (const { name } of [...e.attributes]) if (!KEPT.has(name) && !name.startsWith('aria-') && (ids || name !== 'data-target' || e.localName !== 'a')) e.removeAttribute(name);
  }
  const shown = root.cloneNode(true);
  for (const e of shown.querySelectorAll('style, svg, annotation')) e.remove();
  for (const e of shown.querySelectorAll('p, li, td, th, div, h1, h2, h3, h4, h5, h6, pre, tr, br')) e.append(' ');
  const text = shown.textContent.replace(/\s+/g, ' ').trim();
  const path = /(?:\/Users\/|\/home\/|\b[A-Z]:\\)\S*/.exec(shown.textContent);
  if (path) said.push(`names a place on this computer: ${path[0]}`);
  return { html: root.innerHTML, text, images: [...images], said };
}

/** The real setters: those of the app's own page. Loaded when there is something to export. */
export async function realSetters() {
  const [{ chartPicture }, { paintBlocks }] = await Promise.all([import('./charts.js'), import('./lang/code.js')]);
  return {
    // as MathML, which browsers show with no style sheet or fonts
    math: (tex, e) => {
      e.innerHTML = katex.renderToString(tex, { ...MATH_OPTIONS, output: 'mathml', displayMode: e.localName === 'div' });
    },
    code: paintBlocks,
    chart: (e) => {
      const [, height] = /height:\s*(\d+)px/.exec(e.getAttribute('style') || '') || [];
      const background = getComputedStyle(document.body).backgroundColor;
      if (background && background !== 'rgba(0, 0, 0, 0)') e.style.backgroundColor = background; // its text is for it
      return chartPicture(e, 720, Number(height) || 360);
    },
  };
}

/** `dialog` asks which notes, and exports them. `call` is the backend. `name` is what the file is called at first. */
export async function showExport(dialog, call, name, onDone) {
  const offered = await call('export_list');
  const ticked = new Set(offered.filter((n) => n.ticked).map((n) => n.id));
  const title = el('input', '', { value: name, required: true, ariaLabel: 'Title' });
  const find = el('input', '', { type: 'search', placeholder: 'Show only…', ariaLabel: 'Show only' });
  const tags = el('select', '', { ariaLabel: 'Tag' });
  tags.append(el('option', 'Any tag', { value: '' }), ...[...new Set(offered.flatMap((n) => n.tags))].sort().map((t) => el('option', t, { value: `#${t}` })));
  const list = el('div', '', { className: 'export-list' });
  const source = el('input', '', { type: 'checkbox' });
  const said = el('div', '', { role: 'status' });
  const go = el('button', '', { type: 'submit' });
  const cancel = el('button', 'Cancel', { type: 'button' });
  const tickAll = el('button', 'Tick these', { type: 'button' });
  const tickNone = el('button', 'Untick these', { type: 'button' });

  const shown = () => {
    const words = find.value.toLowerCase().split(/\s+/).filter(Boolean);
    return offered.filter((n) => (!tags.value || n.tags.includes(tags.value.slice(1))) && words.every((w) => n.title.toLowerCase().includes(w)));
  };
  let ready = null; // what was drawn of the notes ticked, when there is something to read before it is written
  let busy = false;
  const label = () => {
    go.textContent = ready ? 'Export anyway…' : `Export ${ticked.size} note${ticked.size === 1 ? '' : 's'}…`;
    go.disabled = busy || !ticked.size;
  };
  const changed = () => {
    ready = null;
    said.replaceChildren();
    label();
  };
  const draw = () => {
    const now = shown();
    list.replaceChildren();
    for (const [group, heading] of GROUPS) {
      const notes = now.filter((n) => n.group === group);
      if (!notes.length) continue;
      list.append(el('h3', heading));
      for (const n of notes) {
        const box = el('input', '', { type: 'checkbox', checked: ticked.has(n.id), disabled: Boolean(n.undrawn) });
        box.addEventListener('change', () => {
          if (box.checked) ticked.add(n.id);
          else ticked.delete(n.id);
          changed();
        });
        const row = el('label');
        row.append(box, ` ${n.title || 'Untitled'}${n.undrawn ? ' (open it once to export it)' : ''}`);
        list.append(row);
      }
    }
    if (!now.length) list.append(el('p', offered.length ? 'No note like that.' : 'There are no notes to export.'));
  };
  const tick = (on) => {
    for (const n of shown()) if (on && !n.undrawn) ticked.add(n.id); else ticked.delete(n.id);
    draw();
    changed();
  };
  find.addEventListener('input', draw);
  tags.addEventListener('change', draw);
  source.addEventListener('change', changed);
  tickAll.addEventListener('click', () => tick(true));
  tickNone.addEventListener('click', () => tick(false));
  cancel.addEventListener('click', () => dialog.close());

  const form = el('form');
  const row = (...parts) => {
    const p = el('p');
    p.append(...parts);
    return p;
  };
  const withSource = el('label');
  withSource.append(source, ' Include the source of each note (comments and scripts too)');
  form.append(row('Title ', title), row(find, ' ', tags, ' ', tickAll, ' ', tickNone), list, row(withSource), said, row(go, ' ', cancel));
  const open = () => dialog.open && form.isConnected;

  async function prepare() {
    said.textContent = 'Drawing the notes…';
    const drawn = await call('export_pages', { ids: [...ticked] });
    const ids = new Map(drawn.map((p) => [p.title, p.id]));
    const setters = await realSetters();
    const [pages, notices] = [[], []];
    for (const p of drawn) {
      if (p.locked) {
        pages.push({ id: p.id, html: '', text: '', images: [] }); // it goes as it is in the vault
        continue;
      }
      const made = await pageOf(p.html, ids, setters);
      pages.push({ id: p.id, html: made.html, text: made.text, images: made.images });
      for (const s of made.said) notices.push(`${p.title || 'Untitled'}: ${s}`);
    }
    return { pages, notices };
  }

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    if (busy) return;
    busy = true;
    for (const c of form.elements) if (c !== cancel) c.disabled = true;
    try {
      if (!ready) {
        const made = await prepare();
        if (!open()) return;
        said.replaceChildren();
        if (made.notices.length) {
          // to be read before it is written: the second press writes it
          ready = made;
          const ul = el('ul');
          ul.append(...made.notices.slice(0, 200).map((n) => el('li', n)));
          if (made.notices.length > 200) ul.append(el('li', `and ${made.notices.length - 200} more`));
          said.append(el('strong', 'Before you export:'), ul);
          return;
        }
        ready = made;
      }
      const { codeStyle } = await import('./lang/code.js');
      const done = await call('export_html', { title: title.value.trim() || 'Notes', pages: ready.pages, source: source.checked, codeStyle: codeStyle() });
      if (!done) {
        ready = null; // no place was picked
        said.textContent = '';
        return;
      }
      if (open()) dialog.close();
      onDone(`Exported to ${done.path} (${sizeText(done.bytes)}). It is not encrypted.${done.bytes > BIG ? ' It is big: some browsers will be slow to open it.' : ''}`);
    } catch (why) {
      ready = null;
      said.textContent = String(why);
    } finally {
      busy = false;
      for (const c of form.elements) c.disabled = false;
      label();
    }
  });

  dialog.replaceChildren(
    el('h2', 'Export as HTML'),
    el('p', 'One file with the notes ticked and the images they show, for any browser. It is not encrypted, and whoever has it can read every note in it but the locked ones, which need the password each has here.'),
    form,
  );
  draw();
  label();
  dialog.showModal();
  title.focus();
}
