// An in-memory stand-in for the Rust backend, with the shapes the page reads. State is on
// `window.__mock` so a suite can seed notes, make a command fail or answer late.
//
//   __mock.notes   Map of id to note        __mock.calls   [command, args] in order
//   __mock.fail    { command: error }       __mock.delay   { command: (args) => ms }
//   __mock.vaultGone   what `status` says once a delete has closed the vault

const M = (window.__mock = window.__mock || { notes: new Map(), calls: [], fail: {}, delay: {}, vaultGone: false });

const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const byTitle = (t) => [...M.notes.values()].find((n) => n.title === t);

/** `<link to="X"/>` becomes a note link, missing when there is no such note; the rest is escaped text. */
function render(content) {
  const img = /^<image path=(["'])(.*)\1 alt=\1(.*)\1\/>$/.exec(content);
  if (img) return `<p><img src="media://localhost/file/${encodeURIComponent(img[2])}" alt="${esc(img[3])}"></p>`;
  const re = /<link to="([^"]*)"\/>/g;
  let out = '';
  let last = 0;
  let m;
  while ((m = re.exec(content))) {
    out += esc(content.slice(last, m.index));
    const missing = !byTitle(m[1]);
    out += `<a data-target="${esc(m[1])}" ${missing ? 'class="missing"' : 'href="#"'}>${esc(m[1])}</a>`;
    last = m.index + m[0].length;
  }
  out += esc(content.slice(last));
  return `<p>${out.replace(/\n\n/g, '</p><p>')}</p>`;
}

const handlers = {
  list_vaults: () => [],
  status: () => ({ mode: M.vaultGone ? 'none' : 'scratch', path: null }),
  new_scratch: () => {
    M.notes.clear();
    return { mode: 'scratch', path: null };
  },
  list_notes: () => [...M.notes.values()].map((n) => ({ id: n.id, title: n.title, label: n.title.trim() || `Untitled (${n.id.slice(0, 8)})` })).sort((a, b) => a.title.localeCompare(b.title)),
  note_label: ({ id, title }) => title.trim() || `Untitled (${id.slice(0, 8)})`,
  get_note: ({ id }) => (M.notes.has(id) ? { ...M.notes.get(id) } : null),
  open_note: ({ title }) => {
    const exact = byTitle(title);
    const prefixed = [...M.notes.values()].filter((n) => title && n.title.startsWith(title));
    const one = exact || (prefixed.length === 1 ? prefixed[0] : null);
    if (!one) throw `no note titled "${title}"`;
    return { ...one };
  },
  save_note: ({ note }) => {
    const clash = [...M.notes.values()].find((n) => n.title && n.title === note.title.trim() && n.id !== note.id);
    if (clash) throw `a note titled "${note.title}" already exists`;
    const fields = note.fields.filter((f) => f.name.trim()).map((f) => ({ ...f }));
    M.notes.set(note.id, { ...note, title: note.title.trim(), fields });
    return { revision: 1, modified: 'now', content: note.content, fields };
  },
  render: ({ content }) => render(content),
  delete_note: ({ noteId }) => {
    if (!M.notes.delete(noteId)) throw 'that note is gone';
  },
  delete_vault: () => ({ mode: 'none', path: null }),
  lock: () => ({ mode: 'none', path: null }),
  save_scratch: () => ({ mode: 'vault', path: '/tmp/mock.vault.db' }),
  open_external: () => null,
  prettify: ({ content }) => content,
  view_file: ({ path }) => (/\.png$/i.test(path) ? render(`<image path="${path}" alt="${path.split('/').pop()}"/>`) : null),
  content_types: () => ({ default: 'text/vnd.coqui', types: [['text/vnd.coqui', 'Rana'], ['text/markdown', 'Markdown'], ['text/plain', 'Plain text']], markup: ['text/vnd.coqui'] }),
  complete_path: ({ typed }) => (typed === '/Pics/' ? [{ name: 'a.png', is_dir: false }] : typed.startsWith('/Pi') ? [{ name: 'Pics', is_dir: true }, { name: 'Pic.PNG', is_dir: false }] : []),
  list_dir: ({ path }) => {
    const here = path || '/work';
    const at = (n) => `${here === '/' ? '' : here}/${n}`;
    return { path: here, parent: here === '/' ? null : here.slice(0, here.lastIndexOf('/')) || '/', entries: [{ name: 'src', path: at('src'), is_dir: true }, { name: 'a.txt', path: at('a.txt'), is_dir: false }, { name: 'Pic.PNG', path: at('Pic.PNG'), is_dir: false }] };
  },
};

export async function invoke(cmd, args = {}) {
  M.calls.push([cmd, JSON.parse(JSON.stringify(args))]);
  if (M.fail[cmd]) throw M.fail[cmd];
  if (M.delay[cmd]) await new Promise((r) => setTimeout(r, M.delay[cmd](args)));
  const handler = handlers[cmd];
  if (!handler) throw `mock: no command ${cmd}`;
  return handler(args);
}

