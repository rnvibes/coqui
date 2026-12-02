import { el, icon } from './dom.js';
import { openAnnotate, quoteOf, watchSelection } from './annotate.js';

/**
 * Stage viewer for files picked in the Files tab (PDF, EPUB, Markdown, images).
 * Leaves the underlying note untouched and restores it when closed.
 */
export function createStage({
  stageEl,
  viewEl,
  editEl,
  isDialogOpen,
  getMode,
  enqueue,
  call,
  decorate,
  onLinkClick,
  syncAndSave,
  showLoaded,
  openById,
  refreshSidebar,
  paintModeline,
  setMessage,
}) {
  let staged = null; // { stop: AbortController, session, entry, chunks }
  const lastAnnotatedByPath = new Map();
  const citationByPath = new Map();
  // the scans started when a PDF or EPUB is opened (see `prepare_citation`), so a quote waits for no more than what is
  // left of one
  const preparing = new Map();
  const isCitable = (path) => /\.(pdf|epub)$/i.test(path);

  let scrollTimer = 0;
  stageEl.addEventListener(
    'scroll',
    () => {
      stageEl.classList.add('is-scrolling');
      clearTimeout(scrollTimer);
      scrollTimer = setTimeout(() => stageEl.classList.remove('is-scrolling'), 900);
    },
    { passive: true },
  );

  /** Let the stage go: end its reading, show again what was under it. */
  function close() {
    if (!staged) return;
    const { stop, session, entry, chunks } = staged;
    const scrollTop = stageEl.scrollTop;
    staged = null;
    if (entry) {
      call('set_last_viewed_file', {
        file: { path: entry.path, name: entry.name, scroll_top: scrollTop, chunks: chunks || 0 },
      }).catch(() => {});
    }
    stop.abort();
    if (session !== null) call('view_close', { session }).catch(() => {});
    stageEl.hidden = true;
    stageEl.replaceChildren();
    const mode = getMode();
    viewEl.hidden = mode === 'edit';
    editEl.hidden = mode !== 'edit';
    paintModeline();
  }

  function currentSection() {
    const top = stageEl.getBoundingClientRect().top + 24;
    let current = 1;
    for (const h of stageEl.querySelectorAll('.viewed h2')) {
      const m = /^(?:Page|Chapter) (\d+)/.exec(h.textContent.trim());
      if (!m) continue;
      if (h.getBoundingClientRect().top <= top) current = Number(m[1]);
      else break;
    }
    return current;
  }

  /** The button on the stage: the file becomes a note in the vault, and that note is shown. */
  async function importStaged(entry) {
    if (!(await syncAndSave())) return;
    let made;
    try {
      const args = /\.(?:pdf|epub)$/i.test(entry.path) ? { path: entry.path, page: currentSection() } : { path: entry.path };
      made = await call('import_file', args);
    } catch (e) {
      return setMessage(String(e));
    }
    await showLoaded(made); // lets the stage go
  }

  /** Selected text in a viewed file can be kept as a quote in a note: an icon at the end of the selection opens the form. */
  function quoteFrom(sheet, page, entry, signal) {
    watchSelection(page, sheet, {
      signal,
      onPick: async (text, at, released) => {
        let citation = citationByPath.get(entry.path) ?? null;
        if (!citation) {
          try {
            await preparing.get(entry.path);
            const cite = await call('ensure_citation', { path: entry.path });
            if (cite?.title) {
              citation = cite;
              citationByPath.set(entry.path, citation);
              if (cite.created) void refreshSidebar();
            }
          } catch {
            // proceed without a citation tag if extraction is unavailable
          }
        }
        const citationTag = citation?.title ?? null;
        let existing = null;
        const lastTitle = lastAnnotatedByPath.get(entry.path);
        if (lastTitle) {
          try {
            existing = await call('open_note', { title: lastTitle });
          } catch {
            lastAnnotatedByPath.delete(entry.path);
          }
        }
        let fresh = null;
        if (!existing) {
          try {
            fresh = await call('fill_template', {
              template: '@:/template/annotation',
              vars: { quote: quoteOf(text), path: entry.path, file: entry.name, reference: citationTag ?? entry.name },
            });
          } catch {
            fresh = null;
          }
        }
        openAnnotate(sheet, {
          fresh,
          text,
          path: entry.path,
          name: entry.name,
          at,
          existing,
          citationTag,
          citation,
          onSaveCitation: citationTag
            ? async ({ entryType, fields }) => {
                const saved = await call('update_citation_fields', { title: citationTag, entryType, fields });
                citationByPath.set(entry.path, saved);
              }
            : null,
          commit: (n) => call('save_note', { note: n }),
          done: (savedTitle) => {
            lastAnnotatedByPath.set(entry.path, savedTitle);
            document.getSelection().removeAllRanges();
            void refreshSidebar();
          },
          closed: released,
        });
      },
    });
  }

  /**
   * A long file is read as it is scrolled: when the end of what is shown comes near, the next piece is asked for and
   * added after it. What is added stays, so text can be selected across pieces. Ends with `signal`.
   */
  function readOn(page, session, signal, state) {
    const end = el('div', '', { className: 'view-end' });
    page.append(end);
    let loading = false;
    const watch = new IntersectionObserver(
      async (seen) => {
        if (loading || !seen.some((s) => s.isIntersecting)) return;
        loading = true;
        try {
          const [html, more] = await call('view_more', { session });
          if (signal.aborted) return; // the stage was let go while this was on its way
          const piece = el('div');
          piece.innerHTML = html;
          decorate(piece);
          end.before(...piece.childNodes);
          if (state) state.chunks += 1;
          if (!more) return finish();
        } catch (e) {
          if (signal.aborted) return;
          setMessage(String(e));
          return finish();
        }
        loading = false;
        // still in sight after the add (a short piece): look again
        watch.unobserve(end);
        watch.observe(end);
      },
      { root: stageEl, rootMargin: '0px 0px 1500px 0px' },
    );
    function finish() {
      watch.disconnect();
      end.remove();
    }
    signal.addEventListener('abort', () => watch.disconnect(), { once: true });
    watch.observe(end);
  }

  /** A locked PDF: the stage holds a password prompt; a right password opens the file, a wrong one asks again. */
  function askPassword(entry, restore, wrong) {
    close(); // another file was on it
    const form = el('form', '', { className: 'pdf-unlock' });
    const input = el('input', '', { type: 'password', name: 'password', autocomplete: 'off', required: true });
    input.setAttribute('aria-label', 'PDF password');
    const submit = el('button', 'Unlock', { type: 'submit' });
    const note = el('p', wrong ? 'That password did not open it. Try again.' : '', { role: 'alert' });
    form.append(el('h4', entry.name), el('p', 'This PDF is password protected.'), input, ' ', submit, note);
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      if (!input.value) return;
      submit.disabled = true;
      try {
        await call('pdf_unlock', { path: entry.path, password: input.value });
      } catch (e) {
        submit.disabled = false;
        input.value = '';
        input.focus();
        note.textContent = /PDF_PASSWORD_INVALID/.test(String(e)) ? 'That password did not open it. Try again.' : String(e);
        return;
      }
      await viewFile(entry, restore);
    });
    stageEl.hidden = false;
    viewEl.hidden = true;
    editEl.hidden = true;
    stageEl.replaceChildren(form);
    setMessage('');
    input.focus();
  }

  /** A file from the Files tab on the stage; the backend says what it is. */
  async function viewFile(entry, restore = null) {
    if (isDialogOpen()) return;
    let viewed;
    try {
      viewed = await call('view_file', { path: entry.path });
    } catch (e) {
      if (/PDF_PASSWORD_(?:REQUIRED|INVALID)/.test(String(e))) return askPassword(entry, restore, /INVALID/.test(String(e)));
      return setMessage(String(e));
    }
    if (viewed === null) return; // not a kind of file the viewer opens
    if (isCitable(entry.path) && !citationByPath.has(entry.path) && !preparing.has(entry.path)) {
      preparing.set(entry.path, call('prepare_citation', { path: entry.path }).catch(() => {}));
    }
    close(); // another file was on it
    const page = el('div', '', { className: 'viewed' });
    // a link in a viewed file opens in the browser like any other: the window never follows one itself
    page.addEventListener('click', onLinkClick);
    page.addEventListener('auxclick', onLinkClick);
    page.innerHTML = viewed.html;
    decorate(page);
    let loadedChunks = 0;
    let moreChunks = viewed.session !== null;
    if (viewed.session !== null && restore?.chunks > 0) {
      for (let i = 0; i < restore.chunks; i += 1) {
        try {
          const [html, more] = await call('view_more', { session: viewed.session });
          const piece = el('div');
          piece.innerHTML = html;
          decorate(piece);
          page.append(...piece.childNodes);
          loadedChunks += 1;
          moreChunks = more;
          if (!more) break;
        } catch {
          moreChunks = false;
          break;
        }
      }
    }
    // positioned, and not the one that scrolls: the Annotate icon and form scroll along with the text
    const sheet = el('div', '', { className: 'staged' });
    // the title, and in its upper right corner the button that keeps the file in the vault (for the kinds that can be)
    const head = el('div', '', { className: 'stage-head' });
    head.append(el('h4', entry.name));
    const kept = viewed.kept;
    if (kept && kept.same) {
      // this very file is in the vault already: the corner says so, and opens that note
      const open = el('button', '', { type: 'button', className: 'stage-import stage-kept', title: `Already in the vault as "${kept.title}": open it` });
      open.setAttribute('aria-label', 'Open in vault');
      open.append(icon('check-circle'));
      open.addEventListener('click', () => enqueue(() => openById(kept.id)));
      head.append(open);
    } else if (viewed.importable) {
      // a file that changed since it was kept is a new note; say which one it was kept as before
      if (kept) head.insertBefore(el('span', `An earlier version is kept as ${kept.title}`, { className: 'stage-hint' }), null);
      const title = /\.pdf$/i.test(entry.path)
        ? 'Keep current page in the vault as a note'
        : /\.epub$/i.test(entry.path)
          ? 'Keep current chapter in the vault as a note'
          : 'Keep this file in the vault as a note';
      const keep = el('button', '', { type: 'button', className: 'stage-import', title });
      keep.setAttribute('aria-label', 'Keep in vault');
      keep.append(icon('box-arrow-down'));
      keep.addEventListener('click', () => enqueue(() => importStaged(entry)));
      head.append(keep);
    }
    sheet.append(head, page);
    stageEl.replaceChildren(sheet);
    const stop = new AbortController();
    staged = { stop, session: viewed.session, entry, chunks: loadedChunks };
    setMessage('');
    if (document.activeElement) document.activeElement.blur();
    viewEl.hidden = true;
    editEl.hidden = true;
    stageEl.hidden = false;
    stageEl.scrollTop = restore?.scrollTop ?? 0;
    if (moreChunks) readOn(page, viewed.session, stop.signal, staged);
    if (viewed.quotable) quoteFrom(sheet, page, entry, stop.signal);
    paintModeline();
  }

  /**
   * A page of the app's own on the stage, in place of the note: the calendar, or a page of Settings (a node, not HTML). It is drawn by the caller, which hears its
   * clicks (`onClick`); it is not a file, so nothing is kept of it, and it goes as a file does, when `close` is called or
   * a note is shown. Drawn again, it takes the place of what it showed before.
   */
  function showPanel(html, { kind, title, onClick, keepFocus = false }) {
    if (staged && !staged.panel) close(); // a file was on it
    const page = el('div', '', { className: `staged-panel staged-${kind}` });
    if (typeof html === 'string') page.innerHTML = html;
    else page.append(html); // a page built by the caller, as Settings' are
    if (onClick) page.addEventListener('click', onClick);
    const panelLinkClick = (e) => {
      if (e.defaultPrevented) return;
      onLinkClick(e);
    };
    page.addEventListener('click', panelLinkClick);
    page.addEventListener('auxclick', panelLinkClick);
    stageEl.replaceChildren(page);
    staged = { stop: new AbortController(), session: null, entry: null, chunks: 0, panel: kind, title };
    setMessage('');
    if (!keepFocus && document.activeElement) document.activeElement.blur();
    viewEl.hidden = true;
    editEl.hidden = true;
    stageEl.hidden = false;
    paintModeline();
    return page;
  }

  return {
    get current() {
      return staged;
    },
    viewFile,
    showPanel,
    close,
  };
}
