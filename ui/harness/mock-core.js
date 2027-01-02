// An in-memory stand-in for the Rust backend, with the shapes the page reads. State is on
// `window.__mock` so a suite can seed notes, make a command fail or answer late.
//
//   __mock.notes   Map of id to note        __mock.calls   [command, args] in order
//   __mock.fail    { command: error }       __mock.delay   { command: (args) => ms }
//   __mock.vaultGone   what `status` says once a delete has closed the vault
//   __mock.ui          Map of `scope\0key` to the JSON text the interface keeps (ui_state)

// (a second pane, a page in a frame, has the first's: one vault)
const shared = window.parent !== window ? window.parent.__mock : null;
const M = (window.__mock = shared || window.__mock || { notes: new Map(), calls: [], fail: {}, delay: {}, vaultGone: false, ui: new Map() });

// The window lands on today's journal (Settings ▸ Vault ▸ Opening). The suites start from a blank note, so the settings
// say so, but for `?landing=journal` (the landing suite), where today is the day by the clock, as for the backend.
if (new URLSearchParams(location.search).get('landing') === 'journal') {
  const d = new Date();
  M.today = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
} else if (!M.notes.has('builtin:settings')) {
  M.notes.set('builtin:settings', { id: 'builtin:settings', title: '@:/settings', content: '', content_type: 'text/vnd.rana', tags: [], fields: [{ name: 'ui.landing', text: 'blank' }] });
}

const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
/** The note a file was kept as, if it was: `same` unless the test says the file has changed since (`M.changed`). */
const keptOf = (path) => {
  const note = [...M.notes.values()].find((n) => n.fromFile && n.fields.some((f) => f.name === 'coqui:captured-path' && f.text === path));
  return note ? { id: note.id, title: note.title, same: !(M.changed || []).includes(path) } : null;
};
/** A note as the backend gives it to the page. */
const seen = (id) => {
  const n = M.notes.get(id);
  if (!n) return null;
  // a keyring is `ring: { password, open }` here, and a member of one `sealed: { ring: <the keyring's id> }`, which is as open
  // as its keyring is (design/KEYRING.design.md)
  if (n.ring) {
    const { ring, ...rest } = n;
    return { revision: 1, ...rest, lock: ring.open ? 'open' : 'locked' };
  }
  if (!n.sealed) return { revision: 1, ...n };
  const { sealed, ...rest } = n;
  const keyring = sealed.ring ? M.notes.get(sealed.ring) : null;
  const lock = keyring ? keyring.ring : sealed;
  const of = keyring ? { keyring: keyring.title } : {};
  return lock.open ? { revision: 1, ...rest, ...of, lock: 'open' } : { revision: 1, ...rest, ...of, content: '', content_type: 'vnd.note-encrypted', lock: 'locked' };
};
/** The keyring whose key opens a note: the note's own, if it is one, or its keyring's. */
const ringOf = (n) => (n?.ring ? n : n?.sealed?.ring ? M.notes.get(n.sealed.ring) : null);
const uiRows = M.ui; // `__mock.ui`: the interface's kept state, key `scope\0key` to JSON text
const byTitle = (t) => [...M.notes.values()].find((n) => n.title === t);

/**
 * The page for `content`: `<link to="X"/>` is a note link, missing when there is no such note; `<image path="X"/>` is a file
 * on disk (with the button to import it, when the note it is in is known); `<image note="X"/>` is the image kept in a note;
 * the rest is escaped text. An image kept in the vault is its picture.
 */
function render(content, contentType, noteId) {
  // the real renderer draws a `<code>` block as <pre><code> (backtick fences are inline code in Rana, not blocks)
  // and an input, in its ```rana-in fence, as a code block of that language
  if (contentType === 'vnd.note-repl') {
    return content
      .replace(/<code>\n([\s\S]*?)\n<\/code>/g, (_, b) => `<pre><code>${esc(b)}</code></pre>`)
      .replace(/(`{3,})rana-in\n([\s\S]*?)\n\1/g, (_, f, b) => `<pre><code class="language-rana-in">${esc(b)}</code></pre>`);
  }
  if (contentType && contentType.startsWith('image/') && noteId) return `<p><img src="media://localhost/note/${noteId}" alt=""></p>`;
  // a table of contents: its `*` lines as nested lists, `[[Title]]` as links
  if (noteId && (M.notes.get(noteId)?.tags || []).includes('TOC')) {
    let html = '';
    let depth = 0;
    for (const line of content.split('\n')) {
      const m = /^(\*+) (.*)$/.exec(line);
      if (!m) continue;
      const d = m[1].length;
      if (d > depth) html += '<ul><li>'.repeat(d - depth);
      else html += '</li>' + '</ul></li>'.repeat(depth - d) + '<li>';
      depth = d;
      html += esc(m[2]).replace(/\[\[([^\]]+)\]\]/g, (_, t) => `<a data-target="${t}" href="#">${t}</a>`);
    }
    return html + '</li></ul>'.repeat(depth);
  }
  const re = /<link to="([^"]*)"\/>|<image (path|note)=(["'])(.*?)\3(?: alt=\3(.*?)\3)?(?: width=\3(.*?)\3)?\/>|<script( draft)?( disabled)?>([\s\S]*?)<\/script>|<interstitial-log((?:\s+[a-z]+(?:="[^"]*")?)*)\s*\/>/g;
  let out = '';
  let last = 0;
  let m;
  while ((m = re.exec(content))) {
    out += esc(content.slice(last, m.index));
    if (m[0].startsWith('<interstitial-log')) {
      // what the tag says: sort, the day it is for, and whether it is disabled (alone is true); with no word on disabled, a day that is not today is
      const log = Object.fromEntries([...m[10].matchAll(/([a-z]+)(?:="([^"]*)")?/g)].map((a) => [a[1], a[2] ?? '']));
      const boxShown = log.disabled !== undefined ? log.disabled === 'false' : log.date === undefined || log.date === (M.today || '2026-11-18');
      // the log of the note's time fields, as a table, with the box to log the next entry
      const fields = ((noteId && M.notes.get(noteId)?.fields) || []).filter((f) => /^\d\d:\d\d$/.test(f.name)).sort((a, b) => (log.sort === 'descending' ? b.name.localeCompare(a.name) : a.name.localeCompare(b.name)));
      const cell = (f) => {
        const task = /^\* \[( |x)\] (.*)$/.exec(f.text);
        return task ? `<input type="checkbox"${task[1] === 'x' ? ' checked' : ''} data-task-at="2" data-task-note="${noteId}" data-task-field="${f.name}"> ${esc(task[2])}` : esc(f.text);
      };
      const rows = fields.map((f) => `<tr data-log-entry="${f.name}" data-log-entry-note="${noteId}"><td class="interstitial-time">${Number(f.name.slice(0, 2))}:${f.name.slice(3)}</td><td class="interstitial-text"><p>${cell(f)}</p></td></tr>`).join('');
      const focusAttr = log.focus === 'false' ? '' : ' data-log-focus="true"';
      const entry = `<tr class="interstitial-entry"><td class="interstitial-time interstitial-now"></td><td class="interstitial-text"><input type="text" class="interstitial-log-input" data-log-note="${noteId}"${focusAttr}></td></tr>`;
      out += boxShown || rows ? `<div class="interstitial-log-box"><table class="interstitial-log"><tbody>${boxShown ? entry : ''}${rows}</tbody></table></div>` : '';
    } else if (m[9] !== undefined) {
      // a draft script: its body stands for the text it makes; a disabled one shows nothing
      if (m[7] && !m[8]) {
        const marks = noteId ? ` data-bake-at="${m.index}" data-bake-note="${noteId}"` : '';
        out += `<div class="draft" data-draft-at="${m.index}"${marks}><pre class="draft-text">${esc(m[9].trim())}</pre></div>`;
      }
    } else if (m[1] !== undefined) {
      const missing = !byTitle(m[1]);
      out += `<a data-target="${esc(m[1])}" ${missing ? 'class="missing"' : 'href="#"'}>${esc(m[1])}</a>`;
    } else if (m[2] === 'path') {
      const marks = noteId ? ` data-import-at="${m.index}" data-import-note="${noteId}"` : '';
      out += `<img src="media://localhost/file/${encodeURIComponent(m[4])}"${marks} alt="${esc(m[5] || '')}"${m[6] ? ` style="width: ${esc(/^\d+(\.\d+)?$/.test(m[6]) ? `${m[6]}px` : m[6])}"` : ''}>`;
    } else {
      const media = byTitle(m[4]);
      const field = (n) => media && media.fields.find((f) => f.name === n)?.text;
      out += media && media.media && media.sealed ? `<img src="media://localhost/sealed/${media.id}" data-note-id="${media.id}" data-locked-note="${media.id}" alt="${esc(m[5] || m[4])}">` : media && media.media ? `<img src="media://localhost/note/${media.id}" alt="${esc(m[5] || field('caption') || m[4])}"${field('caption') ? ` title="${esc(field('caption'))}"` : ''}${field('description') ? ` aria-label="${esc(field('description'))}"` : ''}>` : `<span class="missing">no image note titled "${esc(m[4])}" yet</span>`;
    }
    last = m.index + m[0].length;
  }
  out += esc(content.slice(last));
  return `<p>${out.replace(/\n\n/g, '</p><p>')}</p>`;
}

const handlers = {
  capture_target: () => ({ id: 'capture-test', mode: 'scratch', name: 'Scratch', path: null }),
  capture_release: () => {},
  capture_dirty: ({ dirty }) => { M.captureDirty = dirty; },
  capture_hide: () => { M.captureHidden = true; },
  session_note_changed: () => {},
  // the fonts installed on the machine running the harness, as the app lists them (src-tauri/src/fonts.rs), so the font
  // picker holds what it holds in the app
  system_fonts: () => fetch('/__system-fonts').then((r) => (r.ok ? r.json() : []), () => []),
  session_show_main: () => {},
  list_vaults: () => [],
  list_backups: () => [{ vault: '/v/My notes.vault.db', folder: '/b', backups: [{ file: '/b/1', made: '2026-11-24T14:30:05Z', bytes: 3400000 }, { file: '/b/2', made: '2026-11-23T09:00:00Z', bytes: 900 }] }],
  restore_backup: () => null,
  performance_shown: () => {},
  // forty days of a vault growing by about 25 notes a day, search slowing a little with it
  performance_report: ({ build }) => {
    M.performanceAsked = build;
    const day = (i) => new Date(Date.now() - (39 - i) * 86400000).toLocaleDateString('en-CA');
    const snapshots = Array.from({ length: 40 }, (_, i) => ({
      at: `${day(i)}T12:00:00Z`, reason: 'open', build: 'release', version: '0.1.0', notes: 500 + i * 25, images: 40 + i, locked: 3, tags: 60, links: 900 + i * 40, fields: 2000,
      text_bytes: (500 + i * 25) * 3000, image_bytes: (40 + i) * 200000, db_bytes: 30000000 + i * 400000, free_bytes: 1200000, wal_bytes: 4000000, index_bytes: 4000000 + i * 60000,
    }));
    const part = (i, name, mean) => ({ day: day(i), name, build: 'release', warm: true, count: 50, total_us: 50 * mean, max_us: mean * 4, p50_us: mean, p95_us: mean * 2 });
    const daily = snapshots.flatMap((s, i) => [
      { day: day(i), name: 'show note', build: 'release', warm: true, count: 50, total_us: 50 * 6000, max_us: 30000, p50_us: 5000, p95_us: 9000 + i * 50 },
      part(i, 'render: parse', 400), part(i, 'render: scripts', 1500 + i * 20), part(i, 'render: links', 200), part(i, 'render: html', 300), part(i, 'draw', 2500),
      part(i, 'get note', 250),
      { day: day(i), name: 'search', build: 'release', warm: true, count: 30, total_us: 30 * (900 + i * 40), max_us: 9000 + i * 100, p50_us: 700 + i * 30, p95_us: 2000 + i * 80 },
      { day: day(i), name: 'save', build: 'release', warm: true, count: 80, total_us: 80 * 3000, max_us: 15000, p50_us: 2500, p95_us: 5600 },
      { day: day(i), name: 'open vault', build: 'release', warm: false, count: 1, total_us: 900000, max_us: 900000, p50_us: 905000, p95_us: 905000 },
    ]);
    const statements = [
      { shape: 'SELECT n.id, n.title FROM note_search s JOIN notes n ON n.rowid = s.rowid WHERE note_search MATCH ?1 ORDER BY rank LIMIT ?2', count: 1200, total_us: 2400000, max_us: 12000, p50_us: 1400, p95_us: 4500 },
      { shape: 'UPDATE notes SET content = ?1, revision = revision + ? WHERE id = ?2', count: 3200, total_us: 900000, max_us: 4000, p50_us: 181, p95_us: 724 },
    ];
    return { build: 'release', showing: build || 'release', version: '0.1.0', open_seconds: 600, now: snapshots.at(-1), snapshots, daily, statements, store_bytes: 98304 };
  },
  // a locked note is `sealed: { password }` here; its text is kept as it is, and shown to the page only while it is `open`
  lock_note: ({ noteId, password }) => {
    if ([...password].length < 8) throw 'a password needs at least 8 characters';
    Object.assign(M.notes.get(noteId), { sealed: { password, open: true } });
    return seen(noteId);
  },
  lock_open: ({ noteId, password }) => {
    const n = M.notes.get(noteId);
    const keyring = ringOf(n);
    if (keyring) {
      if (keyring.ring.password !== password) throw 'that is not the password of this keyring';
      keyring.ring.open = true;
      return seen(noteId);
    }
    if (n.sealed.password !== password) throw 'that is not the password of this note';
    n.sealed.open = true;
    return seen(noteId);
  },
  lock_close: ({ noteId }) => {
    for (const n of M.notes.values()) if (n.sealed && !n.sealed.ring && (!noteId || n.id === noteId)) n.sealed.open = false;
    const keyring = noteId ? ringOf(M.notes.get(noteId)) : null;
    for (const n of M.notes.values()) if (n.ring && (!noteId || n === keyring)) n.ring.open = false;
    return null;
  },
  keyring_new: ({ title, password }) => {
    if ([...password].length < 8) throw 'a password needs at least 8 characters';
    if ([...M.notes.values()].some((n) => n.title === title)) throw `a note titled "${title}" already exists`;
    const id = `keyring-${title}`;
    M.notes.set(id, { id, title, content: '', content_type: 'vnd.note-keyring', tags: [], fields: [], modified: new Date().toISOString(), ring: { password, open: true } });
    return seen(id);
  },
  lock_change: ({ noteId, password, newPassword }) => {
    const n = M.notes.get(noteId);
    const keyring = ringOf(n);
    if (keyring) {
      if (keyring.ring.password !== password) throw 'that is not the password of this keyring';
      keyring.ring = { password: newPassword, open: true };
      return seen(noteId);
    }
    if (n.sealed.password !== password) throw 'that is not the password of this note';
    n.sealed = { password: newPassword, open: true };
    return seen(noteId);
  },
  lock_remove: ({ noteId, password }) => {
    const n = M.notes.get(noteId);
    if (n.sealed.password !== password) throw 'that is not the password of this note';
    delete n.sealed;
    return seen(noteId);
  },
  lock_draw: ({ noteId }) => ({ html: `<p onclick="x()">${esc(M.notes.get(noteId).content)} <a data-target="Elsewhere" data-id="q">e</a></p><script>x()</script>`, revision: 1 }),
  lock_keep_page: () => true,
  delete_backups: () => null,
  export_list: () => [
    { id: 'x1', title: 'First', group: 'notes', tags: ['a'], ticked: true },
    { id: 'x2', title: 'Second', group: 'notes', tags: [], ticked: true },
    { id: 'x3', title: 'A chat', group: 'chats', tags: [], ticked: false },
  ],
  export_pages: ({ ids }) => ids.map((id) => ({ id, title: { x1: 'First', x2: 'Second', x3: 'A chat' }[id], html: M.exported?.[id] ?? '<p>plain</p>' })),
  export_html: () => (M.exportTo === null ? null : { path: '/tmp/First.html', bytes: 2048 }),
  note_as: ({ content, to }) => `${to.toUpperCase()}:${content}`,
  export_note: ({ title, to }) => (M.exportTo === null ? null : { path: `/tmp/${title}.${to}`, bytes: 64 }),
  copy_view_png: () => null,
  export_view_png: ({ title }) => (M.exportTo === null ? null : { path: `/tmp/${title}.png`, bytes: 4096 }),
  status: () => ({ mode: M.vaultGone ? 'none' : 'scratch', path: null }),
  new_scratch: () => {
    M.notes.clear();
    return { mode: 'scratch', path: null };
  },
  retired_kept: () => [],
  list_notes: () => {
    // what the app keeps for itself (the settings, the chat defaults) is never listed, as in the backend
    const all = [...M.notes.values()].filter((n) => n.id !== 'builtin:settings' && n.id !== 'builtin:template-chat' && !n.fields.some((f) => f.name === 'model-file'));
    const iconOf = (n) => {
      const f = n.fields?.find((x) => x.name === 'icon');
      const v = f?.text?.trim();
      if (!v) return null;
      if (v.startsWith('icon:')) {
        const name = v.slice(5).trim();
        return /^[a-z0-9-]+$/.test(name) ? `icon:${name}` : null;
      }
      const target = all.find((t) => t.title === v && t.media);
      return target ? target.id : null;
    };
    return all
      .map((n) => ({
        id: n.id,
        title: n.title,
        label: n.title.trim() || `Untitled (${n.id.slice(0, 8)})`,
        media: Boolean(n.media),
        icon: iconOf(n),
      }))
      .sort((a, b) => a.title.localeCompare(b.title));
  },
  // Search and batch replace (see src-tauri/src/batch.rs): titles only, read as plain text, a glob or a regular expression
  search_notes: ({ filter }) => {
    const text = (filter.text || filter.title_text || '').trim();
    const glob = (t) => new RegExp(`^${[...t].map((c) => (c === '*' ? '.*' : c.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))).join('')}$`, 'i');
    const test = filter.regex ? new RegExp(text, 'i') : filter.title_mode === 'glob' ? glob(text) : { test: (t) => t.toLowerCase().includes(text.toLowerCase()) };
    return [...M.notes.values()]
      .filter((n) => !n.id.startsWith('builtin:') && test.test(n.title))
      .map((n) => ({ id: n.id, title: n.title, label: n.title, content_type: n.content_type, media: false, locked: false, system: false, created: n.created || '', modified: n.modified || '', tags: n.tags || [], snippet: '', field_value: null }));
  },
  batch_preview: ({ noteIds, op }) => {
    const esc = (c) => c.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const src = op.mode === 'glob' ? [...op.find].map((c) => (c === '*' ? '(.*)' : c === '?' ? '(.)' : esc(c))).join('') : op.mode === 'regex' ? op.find : esc(op.find);
    const re = new RegExp(src, `g${op.case_sensitive ? '' : 'i'}`);
    const items = noteIds.map((id) => {
      const n = M.notes.get(id);
      const after = op.mode === 'plain' ? n.title.replace(re, () => op.replace) : n.title.replace(re, op.replace.replace(/\$\{?(\d+)\}?/g, '$$$1'));
      return after === n.title ? { id, title: n.title, status: 'skip', detail: 'No matches', before: null, after: null } : { id, title: n.title, status: 'change', detail: 'title (1)', before: n.title, after };
    });
    return { summary: 'Replace', affected: items.filter((i) => i.status === 'change').length, skipped: items.filter((i) => i.status === 'skip').length, errors: 0, items };
  },
  batch_apply: ({ noteIds, op }) => {
    const p = handlers.batch_preview({ noteIds, op });
    for (const it of p.items) if (it.status === 'change') M.notes.get(it.id).title = it.after;
    return { applied: p.affected, skipped: p.skipped, summary: p.summary, log_note_id: null, log_note_title: null };
  },
  // the Notes panel (see src-tauri/src/notes_panel.rs): every note but chats and REPLs, newest first or by title
  notes_panel_list: ({ byTitle }) => {
    const all = handlers.list_notes().filter((n) => !/^vnd\.note-(chat|repl)$/.test(M.notes.get(n.id).content_type));
    const at = (n) => M.notes.get(n.id).modified || '';
    const listed = all.map((n) => ({ ...n, icon: n.icon?.startsWith('icon:') ? n.icon.slice(5) : null, icon_src: null, modified: at(n), system: false, locked: Boolean(M.notes.get(n.id).sealed) }));
    return byTitle ? listed : listed.sort((a, b) => at(b).localeCompare(at(a)));
  },
  // the interface's kept state (src-tauri/src/ui_state.rs): a table of (scope, key) -> JSON text, in memory
  ui_state_list: ({ scope = '' }) => [...uiRows].filter(([k]) => k.startsWith(`${scope}\0`)).map(([k, v]) => [k.slice(scope.length + 1), v]),
  ui_state_get: ({ scope = '', key }) => uiRows.get(`${scope}\0${key}`) ?? null,
  ui_state_set: ({ scope = '', key, value }) => { uiRows.set(`${scope}\0${key}`, value); return null; },
  ui_state_delete: ({ scope = '', key }) => { uiRows.delete(`${scope}\0${key}`); return null; },
  // the sidebar as the app draws it with its shipped components and no lists: the rail, the Notes panel listing every
  // note, and the Files panel's mount point (see src-tauri/src/component)
  draw_component: ({ location, focus, note }) => {
    const esc = (t) => String(t).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
    if (location === 'sidebar.collapsed') {
      const panel = (at, label, icon) => `<a href="#" role="button" class="rail-panel" data-panel="${at}" title="${label}" aria-label="${label}"><span class="ph ph-${icon}" aria-hidden="true"></span></a>`;
      return `<nav class="rail" data-location="sidebar.collapsed"><div class="rail-panels">${panel('sidebar.notes', 'Notes', 'notebook')}${M.withChats ? panel('sidebar.chats', 'Chats', 'chat-dots') : ''}${M.withLibrary ? panel('sidebar.library', 'Library', 'books') : ''}${panel('sidebar.files', 'Files', 'folder')}${panel('sidebar.calendar', 'Calendar', 'calendar')}</div><a href="#" role="button" class="rail-fold" data-fold="" title="Fold the sidebar" aria-label="Fold the sidebar"><span class="ph ph-sidebar-simple" aria-hidden="true"></span></a></nav>`;
    }
    // the Chats panel, as the backend draws it, with what the template holds
    if (location === 'sidebar.chats') {
      return '<div class="side-panel chats-panel" data-location="sidebar.chats"><div class="side-head"><strong>Chats</strong><a href="#" role="button" class="side-btn" data-chat-action="new"><span class="ph ph-plus"></span> New chat</a></div><ul class="side-list"></ul></div>';
    }
    // the bar of a chat, or of the template
    if (location === 'sidebar.chats.settings') {
      const n = M.notes.get(note);
      const set = (name) => esc(n.fields.find((f) => f.name === name)?.text ?? '');
      const number = (name, label) => `<label class="chat-setting"><span class="chat-setting-name">${label}</span><input type="number" min="1" step="1" data-bind="fields.${name}" data-note="${n.id}" placeholder="32768" value="${set(name)}"></label>`;
      const top = n.content_type === 'vnd.note-chat'
        ? `<div class="chat-setting"><span class="chat-setting-name">Chat</span><span class="chat-title"><input type="text" aria-label="Title of the chat" autocomplete="off" data-bind="title" data-note="${n.id}" value="${esc(n.title)}"><a href="#" role="button" class="side-btn" data-chat-action="title" data-note="${n.id}" title="Have the model title this chat"><span class="ph ph-sparkle"></span></a></span></div>`
        : '<div class="side-title">New chats</div>';
      return `<div class="side-panel chat-settings" data-location="sidebar.chats.settings">${top}<label class="chat-setting"><span class="chat-setting-name">Thinking</span><input type="checkbox" data-bind="fields.thinking" data-note="${n.id}"${set('thinking') === 'on' ? ' checked' : ''}></label>${set('thinking') === 'on' ? `<label class="chat-setting"><span class="chat-setting-name">Reasoning effort</span><select data-bind="fields.reasoning-effort" data-note="${n.id}"><option value="">Default</option><option value="low">Low</option></select></label>` : ''}${number('max-tokens', 'Max tokens')}${number('context-window', 'Context window')}<label class="chat-system"><span class="chat-setting-name">System prompt</span><textarea data-bind="fields.system-prompt" data-note="${n.id}" rows="6">${set('system-prompt')}</textarea></label></div>`;
    }
    if (location === 'sidebar.library') return '<div class="side-panel library-panel" data-location="sidebar.library"><div class="library-add" data-mount="library-add"></div></div>';
    if (location === 'sidebar.files') return '<div class="file-explorer-mount" data-mount="files" data-location="sidebar.files"></div>';
    // the calendar, much reduced: tabs over lists whose rows say what the focus becomes, and a main page that says its focus
    if (location === 'sidebar.calendar') {
      const list = (u) => `<div class="calendar-tab-panel" data-cal-tab-panel="sidebar.calendar.${u}"${u === 'month' ? '' : ' hidden'}><ul class="calendar-list">${['2026-03-01', '2026-04-01'].map((d) => `<li class="calendar-row"><a href="#" data-cal-view="${u}" data-cal-focus="${d}">${u} ${d}</a></li>`).join('')}</ul></div>`;
      return `<div class="calendar-panel" data-focus-seen="${esc(focus ?? '')}"><div class="calendar-tabs">${['month', 'week', 'day'].map((u) => `<a href="#" role="tab" class="calendar-tab" data-cal-tab="sidebar.calendar.${u}">${u}</a>`).join('')}</div>${['month', 'week', 'day'].map(list).join('')}</div>`;
    }
    if (location.startsWith('main.calendar.')) {
      return `<div class="calendar-main" data-cal-unit="${location.slice(14)}" data-focus-seen="${esc(focus ?? '')}"><h2 class="calendar-title">${location}</h2><nav><a href="#" data-cal-view="${location.slice(14)}" data-cal-focus="2026-05-01">next</a></nav><a href="#" class="cal-event" data-id="n1">an event</a><table><tr><td class="cal-day" data-date="2026-05-02">2</td></tr></table><div class="cal-track" data-date="2026-05-03" style="display:block;height:240px"></div></div>`;
    }
    if (location !== 'sidebar.notes') return `<p class="component-error">no component is at ${esc(location)}</p>`;
    const items = handlers.list_notes().map((n) => {
      const pic = n.icon?.startsWith('icon:')
        ? `<span class="ph ph-${n.icon.slice(5)}" aria-hidden="true"></span>`
        : n.icon
          ? `<img class="note-icon" src="media://localhost/note/${esc(n.icon)}" alt="">`
          : `<span class="ph ph-${n.media ? 'image' : 'note'}" aria-hidden="true"></span>`;
      return `<li>${pic} <a href="#" data-id="${esc(n.id)}">${esc(n.label)}</a></li>`;
    });
    return `<div class="notes-list-aside" data-location="sidebar.notes"><ul>${items.join('')}</ul></div>`;
  },
  set_last_viewed_file: ({ file }) => {
    M.lastViewedFile = file ?? null;
  },
  get_last_viewed_file: () => M.lastViewedFile ?? null,
  note_label: ({ id, title }) => title.trim() || `Untitled (${id.slice(0, 8)})`,
  clone_note_command: ({ id, title }) => {
    const src = M.notes.get(id);
    if (!src) throw 'there is no note to clone';
    if ([...M.notes.values()].some((n) => n.title === title)) throw `a note titled "${title}" already exists`;
    const copy = { ...structuredClone(src), id: `clone-${M.notes.size + 1}`, title };
    M.notes.set(copy.id, copy);
    return copy.id;
  },
  get_note: ({ id }) => seen(id),
  note_meta: ({ id }) => {
    const n = M.notes.get(id);
    if (!n) return null;
    const at = '2026-12-01T10:22:00Z';
    const linked = (from) => [...(from.content?.matchAll(/\[\[([^\]]+)\]\]/g) ?? [])].map((m) => m[1]);
    const byTitle = (t) => [...M.notes.values()].find((x) => x.title === t);
    return {
      created: at,
      modified: at,
      links: linked(n).map((t) => ({ id: byTitle(t)?.id ?? null, title: t })),
      backlinks: [...M.notes.values()].filter((x) => x.id !== id && linked(x).includes(n.title)).map((x) => ({ id: x.id, title: x.title })),
    };
  },
  import_image: ({ noteId, at }) => {
    const note = M.notes.get(noteId);
    const m = note && /^<image path=(["'])(.*?)\1/.exec(note.content.slice(at));
    if (!m) throw 'that image is no longer there: the note has changed since it was shown';
    const name = m[2].split('/').pop();
    let media = [...M.notes.values()].find((n) => n.media && n.fields.some((f) => f.text === m[2]));
    if (!media) {
      media = { id: `media-${M.notes.size}-${name}`, title: name, content: '', content_type: 'image/png', media: true, tags: [name.split('.').pop().toLowerCase()], fields: [{ name: 'coqui:captured-path', text: m[2] }, { name: 'width', text: '300' }, { name: 'height', text: '200' }] };
      M.notes.set(media.id, media);
    }
    note.content = note.content.slice(0, at + '<image '.length) + `note="${media.title}"` + note.content.slice(at + m[0].length);
    return { ...note };
  },
  import_pasted_image: ({ mime }) => {
    const ext = mime === 'image/jpeg' ? 'jpg' : 'png';
    return `Pasted/2026-11-15/00-00-00.${ext}`;
  },
  import_clipboard_image: () => 'Pasted/2026-11-15/00-00-00.png',
  prepare_pasted_image: ({ mime, bytes }) => {
    const ext = mime?.includes('jpeg') ? 'jpg' : 'png';
    return {
      title: `Pasted/2026-11-15/00-00-00.${ext}`,
      mime: mime || 'image/png',
      bytes: bytes || [],
      data_url: 'data:image/png;base64,',
      tags: [ext],
      fields: [{ name: 'coqui:captured-path', text: 'clipboard' }, { name: 'width', text: '128' }, { name: 'height', text: '128' }],
      existing_title: null,
    };
  },
  prepare_clipboard_image: () => null,
  commit_pasted_image: ({ title, tags, fields, mime }) => {
    const id = `media-${M.notes.size + 1}`;
    const n = { id, title, content: '', content_type: mime || 'image/png', media: true, tags: tags || [], fields: fields || [], revision: 1, created: '2026-11-15T00:00:00Z', modified: '2026-11-15T00:00:00Z' };
    M.notes.set(id, n);
    return n;
  },
  // what a call previews as: the note `@(note "Title")` names, as the built-in thumbnail gives it
  preview_call: ({ expr }) => {
    const m = /^\(note "([^"]*)"\)$/.exec((expr || '').trim());
    if (!m) return null;
    const n = byTitle(m[1]);
    if (!n) return { ok: false, show: 'hover', text: `@:/thumbnail/note: there is no note titled ${m[1]}`, html: '' };
    return { ok: true, show: 'hover', text: n.content || '', html: '' };
  },
  // a dragged link is what the suite last put in `M.dragged`
  dragged_doi: () => M.dragged ?? { doi: null, link: false },
  // entries: each `@type{key` is a reference, one without a key is refused
  clipboard_text: () => M.clipboard ?? null,
  import_references: ({ text }) => {
    const out = { made: [], kept: [], errors: [] };
    for (const [, key] of text.matchAll(/@\w+\{(\w*)/g)) {
      if (!key) out.errors.push('an @book has no title and no author');
      else if (byTitle(key)) out.kept.push(key);
      else {
        M.notes.set(`ref-${key}`, { ...M.notes.values().next().value, id: `ref-${key}`, title: key, content: 'the entry', content_type: 'text/vnd.rana', tags: ['bibtex'], fields: [] });
        out.made.push(key);
      }
    }
    if (!out.made.length && !out.kept.length && !out.errors.length) throw 'no BibTeX or .nbib entry was found in it';
    return out;
  },
  import_reference_file: ({ path }) => handlers.import_references({ text: M.files?.[path] ?? '' }),
  reference_from_doi: ({ doi }) => {
    const id = 'imported-doi';
    M.notes.set(id, { ...M.notes.values().next().value, id, title: 'amershi2019', content: doi, content_type: 'text/vnd.rana', tags: ['bibtex'], fields: [] });
    return { title: 'amershi2019', created: true };
  },
  // the microphone: what the suite puts in `M.said` is heard, and `M.saidLast` when it is stopped; `M.draft` is the phrase being said
  dictation_start: () => {
    if (M.noMicrophone) throw M.noMicrophone;
    M.dictation = { id: crypto.randomUUID(), stopped: false };
    return M.dictation.id;
  },
  dictation_next: async () => {
    await new Promise((r) => setTimeout(r, 20));
    const text = (M.said ?? []).splice(0).join(' ');
    const alarm = M.alarm ?? null;
    M.alarm = null;
    if (!M.dictation.stopped) return { text, said: text, draft: text ? null : M.draft ?? null, done: false, missed: false, alarm };
    const all = [text, M.saidLast].filter(Boolean).join(' ');
    return { text: all, said: all, draft: null, done: true, missed: Boolean(M.saidMissed), alarm };
  },
  dictation_stop: () => { M.dictation.stopped = true; },
  dictation_cancel: () => { M.dictation.cancelled = true; },
  transcribe_recording: ({ path }) => `What is said in ${path}.`,
  import_recording: ({ path, text }) => {
    const id = `heard-${path}`;
    M.notes.set(id, { ...M.notes.values().next().value, id, title: `Heard ${path}`, content: text ?? `What is said in ${path}.`, content_type: 'text/vnd.rana', tags: [], fields: [] });
    return { id, title: `Heard ${path}`, created: true };
  },
  import_dropped: ({ path }) => ({ id: `imported-${path}`, title: path, created: true }),
  // dropped and imported files: text by its extension, `.zip` refused, anything else a routine's
  drop_plan: ({ paths }) => paths.map((path) => /\.zip$/i.test(path)
    ? { path, route: 'refused', reason: 'a binary file of a kind Coqui does not take yet' }
    : /\.(wav|mp3|flac|m4a)$/i.test(path) ? { path, route: 'recording', reason: null, tag: `<audio path="${path}"/>` }
    : { path, route: /\.(pdf|epub)$/i.test(path) ? 'source' : /\.n?bib$/i.test(path) ? 'entries' : /\.(png|jpe?g|html)$/i.test(path) ? 'file' : 'text', reason: null }),
  import_text_scan: ({ paths }) => paths.map((path) => {
    const title = path.split('/').pop().replace(/\.[^.]*$/, '');
    return { path, title, status: byTitle(title) ? 'same' : 'new', can_update: false, copy_title: null, error: null };
  }),
  import_text_apply: ({ items }) => items.map(({ path, action, title }) => {
    const id = `imported-${title}`;
    M.notes.set(id, { ...M.notes.values().next().value, id, title, content: `from ${path}`, content_type: 'text/plain', tags: [], fields: [] });
    return { path, action, title, id, by: 'verbatim', error: null };
  }),
  import_file: ({ path }) => {
    const kept = keptOf(path);
    if (kept && kept.same) return { ...M.notes.get(kept.id) };
    const name = path.split('/').pop();
    const ext = name.split('.').pop().toLowerCase();
    const title = byTitle(name) ? `${name} (2)` : name;
    const fields = [{ name: 'coqui:captured-path', text: path }];
    const made = /\.png$/i.test(path)
      ? { id: `media-${M.notes.size}-${name}`, title, content: '', content_type: 'image/png', media: true, tags: [ext], fields }
      : { id: `file-${M.notes.size}-${name}`, title, content: `# ${name}\n\nimported text`, content_type: 'text/markdown', tags: [ext], fields };
    M.notes.set(made.id, { ...made, fromFile: true });
    return { ...made };
  },
  journal: ({ date }) => {
    const day = (date || M.today || '2026-11-18').split('-');
    if (day.length !== 3 || day.some((d) => !/^\d+$/.test(d))) throw `\`${date}\` is not a date: write it as YYYY-MM-DD`;
    const title = `${day[0]}/${day[1]}/${day[2]}`;
    const had = byTitle(title);
    if (had) return { note: { ...had }, saved: true };
    return { note: { id: `journal-${day.join('')}`, title, content: `# ${day.join(' ')}\n\n<interstitial-log date="${day.join('-')}"/>\n`, content_type: 'text/vnd.rana', media: false, tags: ['Journal'], fields: [{ name: 'icon', text: 'icon:notebook', when: null }] }, saved: false };
  },
  open_news: () => {
    if (![...M.notes.values()].some((n) => n.fields.some((f) => f.name === 'coqui:headlines'))) M.notes.set('news', { id: 'news', title: 'News', content: '', content_type: 'text/vnd.rana', tags: [], fields: [{ name: 'coqui:headlines', text: 'true' }] });
    return { ...M.notes.get('news') };
  },
  headlines: () => (M.headlines || []).map((h) => ({ ...h, kept: M.notes.has(h.id) })),
  fetch_headlines: () => {
    if (!M.nextHeadlines) return false;
    M.headlines = M.nextHeadlines;
    M.nextHeadlines = null;
    return true;
  },
  keep_headline: ({ id }) => {
    const h = M.headlines.find((x) => x.id === id);
    M.notes.set(id, { id, title: h.title, content: '', content_type: 'text/vnd.rana', tags: [], fields: [] });
  },
  news_feed: ({ note }) => ({ on: !!M.newsFeeds?.has(note), error: null }),
  set_news_feed: ({ note, on }) => {
    M.newsFeeds ??= new Set();
    M.newsFeeds[on ? 'add' : 'delete'](note);
    return { on, error: null };
  },
  log_entry: ({ noteId, text }) => {
    const note = M.notes.get(noteId);
    if (!note) throw 'that note is gone';
    const key = M.clock || '09:31';
    const field = note.fields.find((f) => f.name === key);
    if (field) field.text = `${field.text}\n\n${text}`;
    else note.fields.push({ name: key, text });
    return { ...note };
  },
  set_log_entry: ({ noteId, field, was, text }) => {
    const note = M.notes.get(noteId);
    const entry = note && note.fields.find((f) => f.name === field);
    if (!entry) throw 'that entry is gone';
    if (entry.text !== was) throw 'the entry has changed since you began to edit it: press Escape, and edit it again';
    if (text) entry.text = text;
    else note.fields = note.fields.filter((f) => f !== entry);
    return { ...note };
  },
  set_field_task: ({ noteId, field, at, done }) => {
    const note = M.notes.get(noteId);
    const entry = note && note.fields.find((f) => f.name === field);
    if (!entry || entry.text.slice(at, at + 3) !== (done ? '[ ]' : '[x]')) throw 'that box is no longer there: the entry has changed since it was shown';
    entry.text = entry.text.slice(0, at) + (done ? '[x]' : '[ ]') + entry.text.slice(at + 3);
    return { ...note };
  },
  bake_script: ({ noteId, at }) => {
    const note = M.notes.get(noteId);
    const m = note && /^<script draft>([\s\S]*?)<\/script>/.exec(note.content.slice(at));
    if (!m) throw 'that draft script is no longer there: the note has changed since it was shown';
    note.content = note.content.slice(0, at) + `<script draft disabled>${m[1]}</script>\n\n${m[1].trim()}` + note.content.slice(at + m[0].length);
    return { ...note };
  },
  open_note: ({ title }) => {
    const exact = byTitle(title);
    const prefixed = [...M.notes.values()].filter((n) => title && n.title.startsWith(title));
    const one = exact || (prefixed.length === 1 ? prefixed[0] : null);
    if (!one) throw `no note titled "${title}"`;
    return seen(one.id);
  },
  save_note: ({ note, base }) => {
    let title = note.title.trim();
    const old = M.notes.get(note.id);
    if (old?.sealed && !(ringOf(old)?.ring ?? old.sealed).open) throw 'this note is locked: unlock it first';
    // a note tagged with a keyring's name is its member, which needs the keyring unlocked; losing the tag, it leaves
    const rings = [...M.notes.values()].filter((n) => n.ring && note.tags.includes(n.title));
    if (rings.length > 1) throw `a note can be in one keyring only, not "${rings[0].title}" and "${rings[1].title}"`;
    const joins = rings[0];
    if (joins && !joins.ring.open) throw `unlock the keyring "${joins.title}" first`;
    const sealed = joins ? { sealed: { ring: joins.id } } : old?.sealed && !old.sealed.ring ? { sealed: old.sealed } : {};
    if (old && base != null && base !== (old.revision ?? 1)) throw 'this note was changed since it was opened';
    if (!title) {
      // as the backend does: a titled note cannot be blanked, and one with no title is given `Note`, `Note/1`, ...
      if (old && old.title) throw `a note needs a title: "${old.title}" cannot be left blank (give it another name, or leave it as it is)`;
      const taken = (t) => [...M.notes.values()].some((n) => n.title === t);
      title = 'Note';
      for (let i = 1; taken(title); i += 1) title = `Note/${i}`;
    }
    const clash = [...M.notes.values()].find((n) => n.title && n.title === title && n.id !== note.id);
    if (clash) throw `a note titled "${title}" already exists`;
    const fields = note.fields.filter((f) => f.name.trim()).map((f) => ({ ...f }));
    const revision = (old?.revision ?? (old ? 1 : 0)) + 1;
    M.notes.set(note.id, { ...note, revision, title, fields, ...(old && old.media ? { media: true, content: '', content_type: old.content_type } : {}), ...(old && old.fromFile ? { fromFile: true } : {}), ...sealed, ...(old && old.ring ? { ring: old.ring, content_type: old.content_type } : {}) });
    return { revision, modified: 'now', title, content: note.content, fields };
  },
  render: ({ content, contentType, noteId }) => render(content, contentType, noteId),
  // what the parts of a note show, for live mode: sums, notes in the vault by title, images kept in it, and blocks as the
  // real page has them; a definition shows nothing
  live_parts: ({ content, parts }) => {
    M.liveAsked = (M.liveAsked || 0) + 1;
    return parts.map(([from, to]) => {
      const text = content.slice(from, to);
      const sum = /^@\(\+((?: \d+)+)\)$/.exec(text);
      if (sum) return { html: `<span class="result">${sum[1].trim().split(' ').reduce((a, b) => a + Number(b), 0)}</span>`, block: false };
      if (text.startsWith('@(define')) return { html: '', block: false };
      if (text.startsWith('@(ul')) return { html: '<ul><li>made</li><li>by a script</li></ul>', block: true };
      if (text.startsWith('@(')) return { html: `<span class="error">${esc(text)} failed</span>`, block: false };
      if (text === '---') return { html: '<hr>', block: true };
      if (text.startsWith('```')) return { html: `<pre><code class="language-${text.slice(3).split('\n')[0]}">${esc(text.split('\n').slice(1, -1).join('\n'))}</code></pre>`, block: true };
      if (text.startsWith('$')) {
        const block = text.startsWith('$$');
        const tex = esc(text.replace(/^\$+\s*|\s*\$+$/g, ''));
        return { html: block ? `<div class="math" data-math="${tex}">${tex}</div>` : `<span class="math" data-math="${tex}">${tex}</span>`, block };
      }
      if (text.startsWith('|')) {
        const rows = text.split('\n').map((l) => l.trim().replace(/^\||\|$/g, '').split('|').map((c) => esc(c.trim())));
        const row = (cells, tag) => `<tr>${cells.map((c) => `<${tag}>${c}</${tag}>`).join('')}</tr>`;
        return { html: `<table><thead>${row(rows[0], 'th')}</thead><tbody>${rows.slice(2).map((r) => row(r, 'td')).join('')}</tbody></table>`, block: true };
      }
      const tag = /^<(?!image)([\w-]+)[^>]*>([^]*)<\/\1>$/.exec(text);
      if (tag && tag[1] === 'mark') return { html: `<mark>${esc(tag[2])}</mark>`, block: false };
      if (tag) return { html: `<div class="${tag[1]}"><p>${esc(tag[2].trim())}</p></div>`, block: true };
      const image = /^<image note="([^"]*)"/.exec(text);
      if (image) return { html: `<img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" alt="${esc(image[1])}">`, block: false };
      const note = [...M.notes.values()].find((n) => n.title === text.slice(2, -2));
      return note ? { html: `<article><p>${esc(note.content)}</p><p><a data-target="Other" href="#">a link in it</a></p></article>`, block: true } : null;
    });
  },
  // where the block being written starts, as rana's open_block reads it, for headings, list items and paragraphs only
  open_block: ({ content }) => {
    const probe = `${content}\uE000`;
    let start = 0;
    let inPara = false;
    let pos = 0;
    for (const line of probe.split('\n')) {
      const item = /^\s*[*+]+[ \t]/.test(line);
      if (line.trim() === '') inPara = false;
      else if (/^#{1,6} /.test(line) || item) (start = pos), (inPara = item);
      else if (!inPara) (start = pos), (inPara = true);
      pos += line.length + 1;
    }
    return Math.min(start, content.length);
  },
  delete_note: ({ noteId }) => {
    if (!M.notes.delete(noteId)) throw 'that note is gone';
  },
  delete_vault: () => ({ mode: 'none', path: null }),
  lock: () => ({ mode: 'none', path: null }),
  session_request_quit: () => null,
  save_scratch: () => ({ mode: 'vault', path: '/tmp/mock.vault.db' }),
  open_external: () => null,
  prettify: ({ content }) => content,
  view_file: ({ path }) => {
    if (/\.png$/i.test(path)) return { html: render(`<image path="${path}" alt="${path.split('/').pop()}"/>`), session: null, quotable: false, importable: true, kept: keptOf(path) };
    if (/\.md$/i.test(path)) {
      const file = M.markdown?.[path];
      if (!file) return null;
      return { html: file.pieces[0], session: file.pieces.length > 1 ? path : null, quotable: true, importable: file.importable !== false, kept: keptOf(path) };
    }
    return null;
  },
  view_more: ({ session }) => {
    const file = M.markdown[session];
    file.asked = (file.asked || 0) + 1;
    return [file.pieces[file.asked], file.asked + 1 < file.pieces.length];
  },
  view_close: ({ session }) => {
    M.closed = [...(M.closed || []), session];
    return null;
  },
  content_types: () => ({ default: 'text/vnd.rana', types: [['text/vnd.rana', 'Rana'], ['vnd.note-chat', 'Chat'], ['vnd.note-repl', 'REPL'], ['vnd.note-calendar', 'Calendar'], ['text/x-scheme', 'Scheme'], ['text/markdown', 'Markdown'], ['text/plain', 'Plain text']], markup: ['text/vnd.rana', 'vnd.note-chat', 'vnd.note-repl', 'vnd.note-calendar'], converts: [['text/vnd.rana', ['text/markdown']], ['text/markdown', ['text/vnd.rana']]] }),
  convert_text: ({ content, to }) => (to === 'text/markdown' ? `MD:${content}` : content.replace(/^MD:/, '')),
  complete_path: ({ typed }) => (typed === '/Pics/' ? [{ name: 'a.png', is_dir: false }] : typed.startsWith('/Pi') ? [{ name: 'Pics', is_dir: true }, { name: 'Pic.PNG', is_dir: false }] : []),
  list_dir: ({ path }) => {
    const here = path || '/work';
    const at = (n) => `${here === '/' ? '' : here}/${n}`;
    return { path: here, parent: here === '/' ? null : here.slice(0, here.lastIndexOf('/')) || '/', entries: [{ name: 'src', path: at('src'), is_dir: true }, { name: 'a.txt', path: at('a.txt'), is_dir: false }, { name: 'Pic.PNG', path: at('Pic.PNG'), is_dir: false }, { name: 'Read.md', path: at('Read.md'), is_dir: false }] };
  },
  entry_types: () => ({ types: ['article', 'book'], orders: { article: ['author', 'title', 'journal'], book: ['author', 'title', 'publisher'] } }),
  prepare_citation: () => null,
  ensure_citation: ({ path }) => M.citations?.[path] ?? null,
  update_citation_fields: ({ title, entryType, fields }) => {
    let out = null;
    for (const c of Object.values(M.citations || {})) {
      if (c?.title === title) {
        c.entry_type = entryType;
        c.fields = { ...fields };
        out = c;
      }
    }
    return out;
  },
  render_chat_markdown: ({ content }) => render(content),
  open_chat: () => {
    const id = `chat-${M.notes.size + 1}`;
    const n = {
      id,
      title: byTitle('Chat 2026-11-14-01:55') ? `Chat 2026-11-14-01:55/${M.notes.size}` : 'Chat 2026-11-14-01:55', // the backend never gives a title twice
      content: '',
      content_type: 'vnd.note-chat',
      tags: ['llm'],
      fields: [
        { name: 'system-prompt', text: "Vague passages of text require a summary of what is salient about the text, extract details, present them and add your background knowledge if you are certain its relevant. Separate facts from your own inference by clearly stating when you are using your own thinking instead of the material presented. Otherwise follow along with the user's requests and try to accomplish what they wish as best you can.", value_type: 'text', value_num: null, value_time: null, has_script: false, script_error: null, read_only: false },
        { name: 'model', text: '', value_type: 'text', value_num: null, value_time: null, has_script: false, script_error: null, read_only: false },
      ],
      media: false,
      revision: 1,
      created: '2026-11-14T01:55:00Z',
      modified: '2026-11-14T01:55:00Z',
    };
    M.notes.set(id, n);
    return n;
  },
  // a note with `model-file` is a model's, as the app has it
  model_list: () =>
    [...M.notes.values()]
      .filter((n) => n.fields.some((f) => f.name === 'model-file'))
      .sort((a, b) => a.title.localeCompare(b.title))
      .map((n) => {
        const caps = n.fields.find((f) => f.name === 'capabilities')?.text || 'chat';
        return { note: structuredClone(n), found: !n.fields.some((f) => f.name === 'path' && f.text.includes('gone')), status: M.models?.[n.id] ?? 'unloaded', chats: caps.includes('chat') || !/embed|projector/.test(caps) };
      }),
  model_status: ({ noteId }) => M.models?.[noteId] ?? 'unloaded',
  model_load: ({ noteId }) => ((M.models ||= {})[noteId] = 'loaded'),
  model_unload: ({ noteId }) => ((M.models ||= {})[noteId] = 'unloaded'),
  model_prepare: () => null,
  set_bound: ({ noteId, prop, control }) => {
    const n = M.notes.get(noteId);
    if (prop === 'title') {
      if (byTitle(control.value) && byTitle(control.value) !== n) throw `a note titled "${control.value}" already exists`;
      n.title = control.value;
      return structuredClone(n);
    }
    const name = prop.replace(/^fields\./, '');
    n.fields = [...n.fields.filter((f) => f.name !== name), { name, text: control.type === 'checkbox' ? (control.checked ? 'on' : 'off') : control.value }];
    return structuredClone(n);
  },
  // `M.setup`: what the model setup is told; `needed` until a model is saved
  setup_needed: () => Boolean(M.setup?.needed),
  setup_state: () => structuredClone(M.setup),
  setup_look: ({ path }) => ({ title: 'Own', path, file: path.split('/').pop(), size: 5e9, capabilities: 'chat', mmproj: '', settings: [['temperature', '0.7']], projectors: structuredClone(M.setup.projectors || []) }),
  setup_projector: ({ path }) => ({ path, file: path.split('/').pop(), size: 9e8, name: 'Own' }),
  setup_search: ({ words }) => structuredClone(M.setup.found[words] || { models: [], too_big: 0, unsupported: 0, gated: 0, unread: 0 }),
  setup_download: ({ repo, choice, projector, folder }) => (M.setup.download = { state: 'running', title: 'Model B', repo, choice, projector, folder, doing: 'a.gguf', done: 1e9, total: 4e9, error: '', path: null, projector_path: null }),
  setup_download_resume: () => Object.assign(M.setup.download, { state: 'running', error: '' }),
  setup_download_clear: () => void (M.setup.download = { state: 'idle' }),
  setup_download_status: () => structuredClone(M.setup.download),
  setup_download_stop: () => void (M.setup.download.state = 'stopped'),
  setup_save: () => {
    M.setup.needed = false;
    return { id: 'own', title: 'Own' };
  },
  // `M.titles` is what the model gives
  chat_title: async ({ noteId }) => {
    const n = M.notes.get(noteId);
    await M.titling;
    if (n.content.trim()) n.title = M.titles;
    return structuredClone(n);
  },
  set_chat_model: ({ noteId, path }) => {
    const n = M.notes.get(noteId);
    n.fields = [...n.fields.filter((f) => f.name !== 'model'), { name: 'model', text: path.split('/').pop().replace('.gguf', '') }];
    return structuredClone(n);
  },
  // what a blank setting of a chat comes to: its model's own, then the default
  chat_inherited_settings: () => [['mmproj-model', 'none'], ['context-window', '32768'], ['max-tokens', '8192']],
  llm_stop: () => null,
  llm_pause: () => null,
  llm_write_on: async ({ before, soFar }) => {
    M.wroteOn = [...(M.wroteOn ?? []), before];
    M.writeSoFar = (text) => soFar.onmessage(text);
    await M.writing;
    if (M.writeFails) throw M.writeFails;
    return { text: `${/\s$/.test(before) ? '' : ' '}Sentence ${M.wroteOn.length}.`, done: false };
  },
  llm_write_stop: () => { M.writeStops = (M.writeStops ?? 0) + 1; return null; },
  llm_chat: async ({ noteId, prompt }) => {
    await M.answering;
    const n = M.notes.get(noteId);
    if (!n) throw 'chat note not found';
    const emitStream = (kind, text) => {
      for (const fn of window.__listeners?.['llm:stream'] || []) fn({ payload: { noteId, kind, text } });
    };
    emitStream('thought', 'thinking...');
    emitStream('delta', 'Mock reply.');
    n.content = [n.content.trim(), `> ${prompt.trim()}`, '<thought>\nthinking...\n</thought>\n\nMock reply.'].filter(Boolean).join('\n\n');
    n.revision += 1;
    return n;
  },
  // a REPL note: the log is its text, and what the fake runs is `(+ a b)` and anything else as "(mock)"
  new_from_template: ({ template }) => {
    if (template !== '@:/template/repl') throw `no template titled "${template}"`;
    const id = `repl-${M.notes.size + 1}`;
    const f = (name, text) => ({ name, text, value_type: 'text', value_num: null, value_time: null, has_script: false, script_error: null, read_only: false });
    const n = { id, title: `REPL 2026-11-18-${M.notes.size}`, content: '', content_type: 'vnd.note-repl', tags: [], fields: [f('prompt', 'rana> '), f('prelude', '; Scheme that runs before every input.')], media: false, revision: 1, created: '2026-11-18T09:00:00Z', modified: '2026-11-18T09:00:00Z' };
    M.notes.set(id, n);
    return n;
  },
  repl_prompt: ({ id }) => M.notes.get(id)?.fields.find((x) => x.name === 'prompt')?.text ?? 'rana> ',
  // what the box needs: every session's inputs, read from their logs as the backend does, and the names this one defined
  repl_session: ({ id }) => {
    const inputs = (n) => [...(n.content || '').matchAll(/(`{3,})rana-in\n([\s\S]*?)\n\1/g)].map((m) => m[2]);
    const repls = [...M.notes.values()].filter((n) => n.content_type === 'vnd.note-repl');
    const history = [...repls.filter((n) => n.id !== id), ...repls.filter((n) => n.id === id)].flatMap(inputs);
    const prelude = M.notes.get(id)?.fields.find((x) => x.name === 'prelude')?.text ?? '';
    const names = [...prelude.matchAll(/\((?:define|def)\s+\(?([^\s()]+)/g)].map((m) => m[1]);
    return { history, names };
  },
  repl_owned_chats: () => [],
  repl_run: ({ id, input, lastNote }) => {
    const n = M.notes.get(id);
    if (!n) throw 'no such note';
    if (input.includes('(car')) throw 'Error: car expects a pair';
    // the input goes in first, as typed, as the backend logs it
    const fence = '```';
    n.content = [n.content.trim(), `${fence}rana-in\n${input}\n${fence}`].filter(Boolean).join('\n\n');
    // a definition gives nothing, and is kept in the prelude
    if (/^\((?:define|def)\s/.test(input.trim())) {
      const prelude = n.fields.find((x) => x.name === 'prelude');
      if (prelude) prelude.text = `${prelude.text}\n${input}`;
      n.revision += 1;
      return { note: n, notice: null, chat: null };
    }
    // a chat is started, or a status asked after: said above the prompt, not logged
    if (input.startsWith('(chat')) {
      // the question stays in the log as a quote, as the backend writes it
      const asked = /"((?:[^"\\]|\\.)*)"/.exec(input)?.[1] ?? '';
      n.content = [n.content.trim(), `> ${asked}`].filter(Boolean).join('\n\n');
      return { note: n, notice: 'chat started in "Chat X": ask (get *last-chat*) in the next input', chat: { handle: 'h1', title: 'Chat X' } };
    }
    if (input.startsWith('(get')) return { note: n, notice: 'model-thinking', chat: null };
    const sum = /^\(\+ (\d+) (\d+)\)$/.exec(input.trim());
    let value = input.includes('*last-note*') ? String(lastNote) : sum ? String(Number(sum[1]) + Number(sum[2])) : '(mock)';
    if (input === '(long)') value = `${'the quick brown fox jumps over the lazy dog '.repeat(12)}${'x'.repeat(400)}`;
    n.content = [n.content.trim(), '<code>\n' + value + '\n</code>'].filter(Boolean).join('\n\n');
    n.revision += 1;
    return { note: n, notice: null, chat: null };
  },
  resolve_tool_approval: () => null,
  open_calendar: ({ title }) => {
    const wanted = (title || 'Calendar').trim();
    const existing = byTitle(wanted);
    if (existing) return { ...existing };
    const id = `cal-${M.notes.size + 1}`;
    const n = {
      id,
      title: wanted,
      content: '',
      content_type: 'vnd.note-calendar',
      tags: ['calendar'],
      fields: [
        { name: 'time-keywords', text: '(:scheduled)' },
        { name: 'duration', text: 'month' },
        { name: 'show-fields', text: '*' },
        { name: 'visible', text: 'true' },
      ],
      media: false,
      revision: 1,
      created: '2026-11-16T00:00:00Z',
      modified: '2026-11-16T00:00:00Z',
    };
    M.notes.set(id, n);
    return n;
  },
  render_calendar: ({ noteId, mode, date }) => {
    const m = mode || 'month';
    const d = date || M.today || '2026-11-18';
    return `<section class="ui-calendar" data-cal-mode="${esc(m)}" data-cal-date="${esc(d)}"${noteId ? ` data-cal-note="${esc(noteId)}"` : ''}><header class="ui-calendar-header"><strong class="ui-calendar-title">${esc(d)} (${esc(m)})</strong></header></section>`;
  },
};

export class Channel {}

export async function invoke(cmd, args = {}) {
  M.calls.push([cmd, JSON.parse(JSON.stringify(args))]);
  if (M.fail[cmd]) throw M.fail[cmd];
  if (M.delay[cmd]) await new Promise((r) => setTimeout(r, M.delay[cmd](args)));
  const handler = handlers[cmd];
  if (!handler) throw `mock: no command ${cmd}`;
  return handler(args);
}

