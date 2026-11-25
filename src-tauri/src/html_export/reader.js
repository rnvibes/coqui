// Shows the notes of an exported file. It is the file's only script: the notes are data.
(() => {
  'use strict';
  const read = (id) => JSON.parse(document.getElementById(id).textContent);
  const [notes, images] = [read('data'), read('images')];
  const byId = new Map(notes.map((n) => [n.id, n]));
  const [main, list, find, tag] = ['note', 'notes', 'find', 'tag'].map((id) => document.getElementById(id));
  const fileTitle = document.title;
  const el = (name, text, props) => Object.assign(document.createElement(name), text === undefined ? {} : { textContent: text }, props);
  const address = (id) => `#/${encodeURIComponent(id)}`;
  const link = (n) => el('a', n.title || 'Untitled', { href: address(n.id) });

  const words = new Map(notes.map((n) => [n.id, `${n.title}\n${n.tags.join('\n')}\n${n.text}`.toLowerCase()]));
  tag.append(el('option', 'All notes', { value: '' }));
  for (const t of [...new Set(notes.flatMap((n) => n.tags))].sort((a, b) => a.localeCompare(b))) tag.append(el('option', t, { value: `#${t}` }));
  tag.hidden = tag.options.length < 2;

  let open = null;
  function drawList() {
    const wanted = find.value.toLowerCase().split(/\s+/).filter(Boolean);
    const shown = notes.filter((n) => (!tag.value || n.tags.includes(tag.value.slice(1))) && wanted.every((w) => words.get(n.id).includes(w)));
    list.replaceChildren(
      ...shown.map((n) => {
        const a = link(n);
        if (n.lock && !n.opened) a.append(' 🔒');
        if (n === open) a.setAttribute('aria-current', 'page');
        const li = el('li');
        li.append(a);
        return li;
      }),
    );
    if (!shown.length) list.append(el('li', 'Nothing found'));
  }

  // ---- locked notes: what is made and read here is said in Coqui's locked.rs ----
  const titles = new Map(notes.map((n) => [n.title, n]));
  const passwords = []; // those that opened one, for as long as the page is open
  const bytes = (b64) => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
  async function keyOf(lock, password) {
    const raw = await crypto.subtle.importKey('raw', new TextEncoder().encode(password.normalize('NFC')), 'PBKDF2', false, ['deriveKey']);
    return crypto.subtle.deriveKey({ name: 'PBKDF2', hash: 'SHA-256', salt: bytes(lock.salt), iterations: 600000 }, raw, { name: 'AES-GCM', length: 256 }, false, ['decrypt']);
  }
  async function part(lock, key, name) {
    const about = new TextEncoder().encode(`coqui-note/1/${name}/${lock.salt}`);
    const plain = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: bytes(lock[name].nonce), additionalData: about }, key, bytes(lock[name].data));
    return JSON.parse(new TextDecoder().decode(plain));
  }
  /** Open a locked note with a password. False if it is another's. */
  async function unlock(n, password) {
    const key = await keyOf(n.lock, password);
    let page;
    try {
      page = await part(n.lock, key, 'page');
    } catch {
      return false;
    }
    if (n.lock.source) n.source = (await part(n.lock, key, 'source')).content;
    Object.assign(n, { html: page.html, text: page.text, images: page.images, opened: true });
    words.set(n.id, `${n.title}\n${n.tags.join('\n')}\n${n.text}`.toLowerCase());
    if (!passwords.includes(password)) passwords.push(password);
    return true;
  }
  function locked(n) {
    const box = el('form', undefined, { className: 'locked' });
    box.append(el('p', 'This note is locked.'));
    if (n.lock.v !== 1) {
      box.append(el('p', 'It was locked by a newer Coqui than the one that made this file.'));
      return box;
    }
    if (!globalThis.crypto?.subtle) {
      box.append(el('p', 'It cannot be opened here: the browser allows that only for a file on this computer or a page on https.'));
      return box;
    }
    const pass = el('input', undefined, { type: 'password', autocomplete: 'off', ariaLabel: 'Password' });
    const go = el('button', 'Unlock', { type: 'submit' });
    const said = el('p', '', { className: 'bad' });
    said.setAttribute('role', 'alert');
    const attempt = async (tries, wrong) => {
      pass.disabled = go.disabled = true;
      said.textContent = wrong ? 'Unlocking…' : '';
      let done = false;
      try {
        for (const t of tries) if ((done = await unlock(n, t))) break;
        said.textContent = done ? '' : wrong;
      } catch (e) {
        said.textContent = `It could not be opened: ${e?.message || e}`;
      }
      pass.value = '';
      pass.disabled = go.disabled = false;
      if (done && open === n) show();
      else if (open === n && wrong) pass.focus();
    };
    box.addEventListener('submit', (e) => {
      e.preventDefault();
      if (pass.value) attempt([pass.value], 'That is not its password.');
    });
    box.append(pass, ' ', go, said);
    if (passwords.length) attempt([...passwords], '');
    return box;
  }

  function wire(root, images) {
    for (const a of root.querySelectorAll('a[data-target]')) {
      const to = titles.get(a.dataset.target);
      if (to) a.href = address(to.id);
      else a.replaceWith(el('span', a.textContent, { className: 'not-here' }));
    }
    for (const img of root.querySelectorAll('img[data-image]')) {
      const src = images[img.dataset.image];
      if (src) img.src = src;
      else img.replaceWith(el('em', `[image: ${img.alt || 'not here'}]`));
    }
    for (const a of root.querySelectorAll('a[href]')) {
      if (!a.getAttribute('href').startsWith('#')) Object.assign(a, { target: '_blank', rel: 'noopener noreferrer' });
    }
    for (const tabs of root.querySelectorAll('.ui-tabs')) {
      tabs.addEventListener('click', (e) => {
        const button = e.target.closest('.ui-tab-btn');
        if (!button || button.closest('.ui-tabs') !== tabs) return;
        for (const b of button.parentElement.querySelectorAll('.ui-tab-btn')) {
          b.classList.toggle('active', b === button);
          b.setAttribute('aria-selected', String(b === button));
        }
        for (const p of tabs.children) if (p.classList.contains('ui-tab-panel')) p.hidden = p.dataset.tabPanel !== button.dataset.tabIndex;
      });
    }
    for (const s of root.querySelectorAll('.ui-spoiler')) {
      s.tabIndex = 0;
      s.addEventListener('click', () => s.classList.toggle('revealed'));
      s.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') s.classList.toggle('revealed');
      });
    }
    // a link to a place in the page is not the address of a note
    root.addEventListener('click', (e) => {
      const href = e.target.closest('a[href^="#"]')?.getAttribute('href');
      if (!href || href.startsWith('#/')) return;
      e.preventDefault();
      root.querySelector(`#${CSS.escape(decodeURIComponent(href.slice(1)))}`)?.scrollIntoView();
    });
  }

  const day = (t) => {
    const d = new Date(t);
    return Number.isNaN(d.getTime()) ? '' : d.toLocaleDateString(undefined, { dateStyle: 'medium' });
  };

  function show() {
    let id = '';
    try {
      id = decodeURIComponent(location.hash.replace(/^#\/?/, ''));
    } catch {
      // not an address
    }
    open = byId.get(id) ?? (id ? null : notes[0]) ?? null;
    document.title = open ? `${open.title || 'Untitled'} · ${fileTitle}` : fileTitle;
    drawList();
    if (!open) return main.replaceChildren(el('p', notes.length ? 'That note is not in this file.' : 'There are no notes in this file.'));
    const head = el('header');
    head.append(el('h1', open.title || 'Untitled'));
    const about = el('p', '', { className: 'about' });
    if (day(open.modified)) about.append(el('time', day(open.modified), { dateTime: open.modified }));
    for (const t of open.tags) {
      const b = el('button', t, { type: 'button', className: 'tag' });
      b.addEventListener('click', () => {
        tag.value = `#${t}`;
        find.value = '';
        drawList();
      });
      about.append(b);
    }
    head.append(about);
    const body = el('article', undefined, { className: 'body' });
    if (open.lock && !open.opened) body.append(locked(open));
    else {
      body.innerHTML = open.html;
      wire(body, open.images ?? images);
    }
    const parts = [head, body];
    const back = open.back.map((b) => byId.get(b)).filter(Boolean);
    if (back.length) {
      const foot = el('footer');
      const ul = el('ul');
      for (const n of back) {
        const li = el('li');
        li.append(link(n));
        ul.append(li);
      }
      foot.append(el('h2', 'Linked from'), ul);
      parts.push(foot);
    }
    if (open.source !== undefined) {
      const details = el('details', undefined, { className: 'source' });
      details.append(el('summary', 'Source'), el('pre', open.source));
      parts.push(details);
    }
    main.replaceChildren(...parts);
    scrollTo(0, 0);
    main.scrollTop = 0;
  }

  find.addEventListener('input', drawList);
  tag.addEventListener('change', drawList);
  addEventListener('hashchange', () => {
    show();
    main.focus({ preventScroll: true });
  });
  show();
})();
