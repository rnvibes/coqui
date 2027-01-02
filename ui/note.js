import { showBackups } from './backups.js';
import { showExport } from './html-export.js';
import { choosePaths, importPaths } from './import-files.js';
import { libraryTakes } from './library-add.js';
import { askKeyring, buildInlineUnlock, buildOpenBar, buildUnlock } from './locked.js';
import { APPS_OWN_MESSAGE, isAppsOwn } from './apps-own.js';
import { createNoteLocks, keepsPage } from './note-locks.js';
import { isBlankDraft } from './draft.js';
import { mergeNotes, sameNote } from './note-merge.js';
import { bindingOf, taskOf } from './bound-value.js';
import { buildAside } from './aside.js';
import { contentTypes, noteType, isMarkupType } from './content-types.js';
import { channel, inHiddenFrame, invoke as appInvoke, listen, scopeMedia, currentVault } from './bridge.js';
import katex from 'katex';
import 'katex/dist/katex.min.css';
import { renderCharts } from './charts.js';
import { renderMath } from './math.js';
import { highlightBlocks } from './lang/code.js';
import { showFullScreenError } from './full-screen-error.js';
import { open as openDialog, save as saveDialog } from '@tauri-apps/plugin-dialog';
import { EditorView, basicSetup } from 'codemirror';
import { keymap } from '@codemirror/view';
import { EditorState, Compartment, Prec } from '@codemirror/state';
import { vim, Vim, getCM } from '@replit/codemirror-vim';

import { el, icon } from './dom.js';
import { tagsEditor } from './tags.js';
import { openContextMenu } from './context-menu.js';
import { createNoteHistory } from './note-history.js';
import { createPanes } from './panes.js';
import { addImageThumbs } from './image-thumb.js';
import { addImportButtons } from './import-button.js';
import { addBakeButtons } from './bake-button.js';
import { buildFeedBar, isFeed } from './feed-bar.js';
import { buildHeadlines, isNews } from './news.js';
import { buildModelBar, isModel } from './model-bar.js';
import { addLogInputs, focusLogInput, logDrafts, logInputText, restoreLogDrafts } from './log-input.js';
import { noteEditorExtensions } from './note-editor.js';
import { createWriteOn } from './write-on.js';
import { createStage } from './stage.js';
import { openExtract, transcludeOf } from './extract.js';
import { openModelSetup } from './model-setup.js';
import { SETTINGS_ID, SETTINGS_TITLE, applySettings, landing, loadSettings, titleSpacing, whenSettingsApplied } from './settings.js';
import { CLEANED_DELIMITERS, cleanTitle, isUnder, lastPart, titleCleanups, titleUnder } from './title-spacing.js';
import { DoubleEsc } from './double-esc.js';
import { lineChanges } from './prettify.js';
import { languageFor } from './lang/language.js';
import { buildEditToolbar } from './edit-toolbar.js';
import { createFieldsEditor, fieldShape } from './note-fields.js';
import { askConfirm, askConflict } from './dialogs.js';
import { createVimScroll } from './vim-scroll.js';
import { wireUiWidgets } from './ui-widgets.js';
import { createEvents } from './events.js';
import { wireDisplay } from './display.js';
import { createNoteRepl } from './note-repl.js';
import { createNoteChat } from './note-chat.js';
import { openPasteImageModal } from './chat-composer.js';
import { removeThoughtBlocks } from './thoughts.js';
import { setCalendarState, wireCalendars } from './calendar.js';
import { createSidebar, loadSidebarState } from './sidebar.js';
import { scopeOf } from './ui-state.js';
import { pageState } from './ui-store.js';
import { createNoteHeader, noteIcon } from './note-header.js';
import { createNoteFooter } from './note-footer.js';
import { createChatHeader, createChatSide } from './chat-side.js';
import { createModeline, mcpNotice } from './modeline.js';
import { findAgain, openFind, selectedText } from './editor-find.js';
import { wysiwyg as wysiwygMode } from './wysiwyg.js';
import { drawWhole, live as liveMode } from './live.js';
import { createDictation } from './dictation.js';

let teardown = null;

/**
 * The one page: a single note. View mode shows it fully rendered; `i` opens
 * the editor, Esc Esc (a double click) returns to the view. Notes are saved on
 * leaving edit mode and with `:w`.
 *
 * `pane` is given to the second pane of a split (panes.js): what the first pane's page does for it. It has no sidebar.
 */
export function showNote(root, status, onLock, notice = '', capture = null, pane = null) {
  if (teardown) teardown();
  root.replaceChildren();
  const vaultId = currentVault();
  const ui = pane ? pageState.share(pane.ui) : pageState.use(scopeOf(status, vaultId)); // what this vault's page was left as (ui-state.js)
  const invoke = (command, args = {}) => appInvoke(command, vaultId ? { ...args, vaultId } : args);

  /** `invoke`, except that a failure after which the vault is closed takes over the window: with no
   *  vault there is no note page to show the error on. */
  async function call(command, args) {
    try {
      return await invoke(command, args);
    } catch (e) {
      const closed = await invoke('status').then((st) => st.mode === 'none', () => false);
      if (closed && !capture) showFullScreenError(root, e);
      throw e;
    }
  }

  // the app opens on a blank note, then lands on today's journal (`land`): nothing is kept until it has something in it (see `isBlank`)
  const note = { id: crypto.randomUUID(), title: '', content_type: noteType(), media: false, tags: [], fields: [], content: '' }; // see putOnPage
  let mode = 'view'; // 'view' or 'edit'
  const RANA = 'text/vnd.rana'; // a note written in Rana, the one type WYSIWYG mode is for
  let vimMode = 'normal';
  const writeOn = createWriteOn({
    ask: (before, onText) => call('llm_write_on', { before, contentType: note.content_type, soFar: channel(onText) }),
    stop: () => call('llm_write_stop').catch(() => {}),
    say: (text, opts) => paintModeline.toast(text, opts),
    fail: (text) => setMessage(text),
  });
  let scratch = status.mode === 'scratch';
  let vaultPath = status.path || null; // where the open vault is saved, once it is
  let everSaved = false;
  let base = null; // the note as the vault had it when the page last read or saved it, with its `revision`
  let promise = null; // the title of a note started from a missing link, until it is saved
  let begun = null; // { note, delimiter } of a New Tagged Note as it was started, until it is saved: the title is the path it is under
  let backTo = null; // the saved note last left for another: where Esc Esc goes from a new note nothing was written in
  const visited = createNoteHistory(); // the notes behind this one and ahead of it (Back and Forward)
  let travelling = null; // { dir, place } while Back or Forward opens a note
  let prefab = null; // a day's journal as it was made ({ title, content, tags, fields }), until something is written in it
  let view = null;
  let savingCapture = false;
  let onCaptureInput = null;
  let onCaptureKey = null;
  const doubleEsc = new DoubleEsc();
  const doubleAlt = new DoubleEsc(); // the same quick double press, for Alt

  // ---- elements -----------------------------------------------------------
  const viewEl = el('div', '', { id: 'note-view' });
  // the note as it is read: what Coqui puts above it, the page, and what Coqui puts under it (the prompt box of a chat or a
  // REPL), all one page that scrolls together
  const noteEl = el('note');
  const headerEl = el('header');
  headerEl.setAttribute('data-tauri-drag-region', 'deep'); // it moves the window, but for its buttons
  const bodyEl = el('div', '', { className: 'note-body' });
  const footerEl = el('footer');
  noteEl.append(headerEl, bodyEl, footerEl);
  viewEl.append(noteEl);
  const editEl = el('div', '', { id: 'note-edit', hidden: true });
  const stageEl = el('div', '', { id: 'stage-view', hidden: true }); // a file being looked at, in place of the note
  const message = el('p', '', { role: 'alert' });
  const modeline = el('div', '', { id: 'modeline' });
  const cmdForm = el('form', '', { hidden: true });
  const cmdInput = el('input', '', { type: 'text', autocomplete: 'off' });
  cmdForm.append(':', cmdInput);

  const titleInput = el('input', '', { type: 'text', name: 'title', autocomplete: 'off', placeholder: 'Note(n)' });
  const titleLabel = el('label', 'Title:', { className: 'meta-label' });
  titleLabel.htmlFor = 'note-title';
  titleInput.id = 'note-title';

  const typeSelect = el('select', '', { name: 'content_type' });
  // a keyring is made with :keyring, not chosen: its option is there to show a keyring's type, never to pick
for (const [value, label] of contentTypes()) typeSelect.append(el('option', `${label} [${value}]`, { value, hidden: value === 'vnd.note-keyring' }));
  const typeLabel = el('label', 'Type:', { className: 'meta-label' });
  typeSelect.id = 'note-type';
  typeLabel.htmlFor = 'note-type';

  const tags = tagsEditor(() => note.tags, () => paintModeline(), { label: false });
  const tagsLabel = el('span', 'Tags:', { className: 'meta-label' });

  const toolbar = el('div', '', { className: 'note-edit-toolbar' });
  // the top of the editor, where the page has its header: the lock is in it, in the same place
  const editHead = el('header', '', { className: 'note-edit-head', hidden: Boolean(capture) });
  editHead.setAttribute('data-tauri-drag-region', 'deep');
  const editorHost = el('div');
  const fieldsEl = el('div', '', { className: 'fields-grid' });
  const mediaEl = el('div', '', { className: 'media-preview' }); // the picture of an image note, above its fields
  // title, type, tags and fields share one grid under the editor: label, control, actions
  const metaEl = el('div', '', { className: 'note-edit-meta' });
  tags.el.classList.add('meta-control');
  titleInput.classList.add('meta-control');
  typeSelect.classList.add('meta-control');
  metaEl.append(titleLabel, titleInput, typeLabel, typeSelect, tagsLabel, tags.el, fieldsEl);
  editorHost.className = 'note-edit-editor';
  // the foot is the page's well, edited: the toolbar, then the title, type, tags and fields. Quick Capture has only the toolbar, on top
  if (capture) editEl.append(toolbar, editorHost, mediaEl, metaEl);
  else editEl.append(editHead, editorHost, mediaEl, toolbar, metaEl);
  const { aside, rail, panel } = buildAside('left');
  const chatSide = createChatSide({
    draw: (id) => call('draw_component', { location: 'sidebar.chats.settings', note: id }),
    onChange: (e) => onBoundChange(e),
    onTitle: (id) => titleChat(id),
  });
  const inSession = window.parent !== window && !capture;
  const shell = pane ? window.parent.parent : window.parent; // the second pane is in a frame of the vault's page
  const postSessionAction = (action) => shell.postMessage({ type: 'coqui:session-action', action }, location.origin);
  const noteHeader = createNoteHeader({
    host: headerEl,
    viewEl,
    textEl: bodyEl,
    menuItems: () => locks.noteMenuItems(),
    onUnlock: () => enqueue(toggleLock),
    onSource: () => enqueue(toggleSource),
    onSplit: () => toggleSplit(),
    sessionActions: inSession ? {
      onCapture: () => postSessionAction('capture'),
      onTransfer: () => postSessionAction('transfer'),
      onShortcut: () => postSessionAction('shortcut'),
    } : null,
  });
  const onSessionMessage = (event) => {
    if (event.origin === location.origin && event.data?.type === 'coqui:session-state') {
      noteHeader.setCanTransfer(Boolean(event.data.canTransfer));
    }
  };
  if (inSession) {
    window.addEventListener('message', onSessionMessage);
    shell.postMessage({ type: 'coqui:session-state-request' }, location.origin);
  }
  const chatHeader = createChatHeader({
    host: noteHeader.slot,
    menuHost: noteHeader.menu,
    onSetup: () => enqueue(() => setupModel({ chat: note.id })),
    onModel: () => enqueue(() => chooseModel(note.id)),
  });
  root.append(...(pane ? [] : [aside]), viewEl, editEl, stageEl, chatSide.el, cmdForm, message, modeline);

  // The split (panes.js). What the sidebar opens goes to the pane with the focus: `active()` is the page in it.
  const panes = pane || capture ? null : createPanes({
    root,
    enqueue: (action) => enqueue(action),
    setMessage: (text) => setMessage(text),
    onChange: () => {
      paintSplit();
      sidebar.markCurrent();
    },
    self: {
      save: async () => { syncFromEditor(); return save(); },
      leaving: () => leaving(),
      take: (left) => take(left),
      focus: () => focusPane(),
      openNote: (title) => openNote(title),
      shown: () => (stage.current ? stageEl : mode === 'edit' ? editEl : viewEl),
    },
  });
  let paneFocused = true; // in the second pane: whether it has the focus, as the first says
  const isFocused = () => (pane ? paneFocused : !panes?.onSecond());
  const inSplit = () => Boolean(pane || panes?.isOpen());
  /** What can be asked of a pane's page from outside it: by the sidebar, the shell, and the other pane. */
  const actions = {
    openById: (id) => enqueue(() => openById(id)),
    openNote: (title) => enqueue(() => openNote(title)),
    promiseNote: (title) => enqueue(() => promiseNote(title)),
    newNote: () => startNote(),
    importNote: () => enqueue(() => importFromMenu(false)),
    newRepl: () => enqueue(() => openRepl()),
    newChat: () => enqueue(() => newChat()),
    link: (e) => onLinkClick(e),
    noteId: () => note.id,
    lock: () => note.lock,
  };
  const active = () => panes?.active() ?? actions;
  /** A file and the calendar are shown in the first pane, which has the sidebar they are of. */
  const toFirst = () => { if (panes?.onSecond()) panes.focus(false); };

  const sidebar = pane ? pane.sidebar : createSidebar({
    ui,
    aside,
    rail,
    panel,
    call,
    decorate: (target) => decorate(target),
    getCurrentId: () => (panes?.onSecond() && panes.page() ? panes.page().noteId() : note.id),
    onOpen: (id) => active().openById(id),
    onLink: (e) => active().link(e),
    onFile: (entry) => { toFirst(); return enqueue(() => stage.viewFile(entry)); },
    // opening Files shows the file last read, unless one is open already
    onFilesShown: () => {
      if (stage.current && !stage.current.panel) return;
      enqueue(async () => {
        if (stage.current && !stage.current.panel) return;
        const last = await call('get_last_viewed_file').catch(() => null);
        if (last && (!stage.current || stage.current.panel)) {
          await stage.viewFile({ path: last.path, name: last.name }, { scrollTop: last.scroll_top, chunks: last.chunks });
        }
      });
    },
    // leaving Files gives the stage up, and the note is back in its place
    onFilesLeft: () => {
      if (stage.current) enqueue(async () => stage.close());
    },
    // the calendar's main view takes the place of the note, as a file does
    showMain: (html, opts) => { toFirst(); return stage.showPanel(html, opts); },
    closeMain: (kind) => { if (stage.current?.panel === kind) stage.close(); },
    onCreateNote: (title) => active().promiseNote(title),
    onNewNote: () => active().newNote(),
    onImportNote: () => active().importNote(),
    getDialog: () => dialogEl,
    onNewRepl: () => active().newRepl(),
    onNewChat: () => active().newChat(),
    onAddModel: () => enqueue(() => setupModel()),
    // picking `/` or `-` for the tree, or how titles are spaced around it: every title cleaned, after asking
    onTitleSpacing: (delimiter) => enqueue(() => cleanUpTitles(delimiter)),
    setMessage: (text) => setMessage(text),
  });
  /** The vault has changed: the list is drawn again, and the other pane reads its note again if that is what changed. */
  const refreshSidebar = () => {
    if (pane) pane.changed();
    else void panes?.page()?.sync();
    return sidebar.refresh();
  };

  // What is known of a note besides its text, under it: for the notes of the Notes panel, not for a chat, a REPL or a feed
  const noteFooter = createNoteFooter({ onTag: (tag) => enqueue(() => sidebar.showTag(tag)), onConvert: (type) => enqueue(() => convertTo(type)) });
  footerEl.append(noteFooter.el);
  const hasMeta = () =>
    !capture && !note.media && !note.lock && !isReplNote() && !isFeed(note) && !isModel(note) &&
    !['vnd.note-chat', 'vnd.note-repl', 'vnd.note-keyring'].includes(note.content_type) && note.title !== '@:/template/chat';
  let metaTicket = 0;
  async function paintMeta() {
    const ticket = ++metaTicket;
    if (!hasMeta()) return noteFooter.hide();
    const meta = await call('note_meta', { id: note.id }).catch(() => null);
    if (ticket !== metaTicket) return;
    noteFooter.show(note, meta);
  }

  // A link to a note that exists opens it; one that does not says so. A link to the web opens
  // in the browser; no link is ever followed by the window itself.
  const onLinkClick = (e) => {
    const note_link = e.target.closest && e.target.closest('a[data-target]');
    if (note_link) {
      e.preventDefault();
      if (e.type === 'auxclick') return;
      const target = note_link.dataset.target;
      if (note_link.classList.contains('missing')) enqueue(() => promiseNote(target));
      else enqueue(() => openNote(target));
      return;
    }
    const web = e.target.closest && e.target.closest('a[href]');
    if (!web) return;
    e.preventDefault();
    if (e.type === 'auxclick') return;
    const href = web.getAttribute('href') || '';
    if (href.startsWith('#') && href.length > 1) {
      const id = href.slice(1);
      const container = web.closest('#stage-view') || viewEl;
      const heading = container.querySelector(`[id="${CSS.escape(id)}"]`);
      heading?.scrollIntoView({ block: 'start' });
      return;
    }
    // the backend opens web and mail addresses, and ignores any other link
    call('open_external', { url: href }).catch((err) => setMessage(String(err)));
  };
  viewEl.addEventListener('click', onLinkClick);
  viewEl.addEventListener('auxclick', onLinkClick); // a middle click must not open a window either
  // Document-wide safety net: external web/mail links anywhere in Coqui (sidebar, stage panels,
  // dialogs, etc.) never navigate the Tauri webview — http(s) links open in Chromium instead.
  const onExternalLink = (e) => {
    if (e.defaultPrevented) return;
    const a = e.target && e.target.closest && e.target.closest('a[href]');
    if (!a || a.hasAttribute('data-target')) return;
    const href = (a.getAttribute('href') || '').trim();
    if (!/^(?:https?:\/\/|mailto:)/i.test(href)) return;
    e.preventDefault();
    if (e.type === 'auxclick') return;
    call('open_external', { url: href }).catch((err) => setMessage(String(err)));
  };
  document.addEventListener('click', onExternalLink);
  document.addEventListener('auxclick', onExternalLink);

  /** A note that holds a setting was saved (from its editor, or by a control on another note's page): apply it now. */
  function appliedSetting(saved) {
    if (saved.id !== SETTINGS_ID && saved.title !== SETTINGS_TITLE) return;
    applySettings(saved.fields);
    pane?.applySettings(saved.fields);
  }

  /** This note was changed in the vault under us: take the saved version. */
  function applySaved(saved) {
    putOnPage(saved, { saved: true, keepCursor: true });
    appliedSetting(saved);
    if (note.lock === 'open') draw(note.id);
  }

  /**
   * The editor's text, all of it, replaced by `text`; the cursor goes to the start unless `keepCursor`. One editor holds
   * every note in turn, so when it is another note's text (`fresh`) its undo history is let go, or undoing would bring the
   * last note's text into this one.
   */
  function setEditorText(text, { keepCursor = false, fresh = false } = {}) {
    if (!view) return;
    if (keepCursor && !fresh) {
      // only what differs, so the cursor stays where it is in the rest
      const changes = lineChanges(view.state.doc.toString(), text.replace(/\r\n?/g, '\n'));
      if (changes.length) view.dispatch({ changes });
      return;
    }
    // the history is part of the basic setup: taken out and put back, it starts empty
    view.dispatch({
      changes: { from: 0, to: view.state.doc.length, insert: text },
      ...(keepCursor ? {} : { selection: { anchor: 0 } }),
      ...(fresh ? { effects: setup.reconfigure([]) } : {}),
    });
    if (fresh) view.dispatch({ effects: setup.reconfigure(basicSetup) });
  }

  /** A note as a place to go back to (note-history.js): one the vault has, or a day of the journal not written in yet. */
  const placeOf = (id, saved, made) => (saved ? { id } : made ? { day: made.title.replaceAll('/', '-') } : null);
  /** The place on show, and how far down it is read. */
  function place() {
    const here = placeOf(note.id, everSaved, prefab);
    return here && { ...here, top: viewEl.scrollTop };
  }

  /**
   * Make `n` the note on the page: the one place that says what a note on the page is. `saved` is whether the vault
   * has it; `promised` the title of the missing link it was started from; `prefab` a day's journal as it was made.
   */
  function putOnPage(n, { saved, promised = null, prefab: made = null, keepCursor = false }) {
    if (everSaved && note.id && note.id !== n.id) backTo = note.id;
    if (!capture && note.id !== n.id) {
      if (travelling) visited.travel(travelling.dir, travelling.place, place());
      else visited.visit(place(), placeOf(n.id, saved, made));
      travelling = null;
    }
    if (note.id !== n.id) dictation.giveUp(); // what is said for one note is not written in another
    const fresh = note.id !== n.id || (note.lock ?? null) !== (n.lock ?? null); // what was open is not to be undone back to
    note.lock = n.lock ?? null;
    note.keyring = n.keyring ?? null;
    note.id = n.id;
    note.title = n.title ?? '';
    note.content_type = n.content_type || noteType();
    note.media = Boolean(n.media);
    note.content = n.content ?? '';
    note.tags = n.tags ?? [];
    note.fields = (n.fields ?? []).map(fieldShape);
    everSaved = saved;
    if (note.lock === 'open') locks.opened(note.id);
    base = saved ? snapshot(n.revision) : null;
    promise = promised;
    begun = null;
    prefab = made;
    setEditorText(note.content, { keepCursor, fresh });
    titleInput.value = note.title;
  }

  /** What the vault says the note on the page is now: locked or not, and in which keyring. */
  async function refreshLock() {
    const n = await call('get_note', { id: note.id }).catch(() => null);
    if (!n || ((n.lock ?? null) === note.lock && (n.keyring ?? null) === note.keyring)) return;
    const joined = n.keyring && n.keyring !== note.keyring;
    note.lock = n.lock ?? null;
    note.keyring = n.keyring ?? null;
    if (note.lock === 'open') locks.opened(note.id);
    typeSelect.disabled = Boolean(note.lock);
    setMessage(joined ? `Locked with the keyring “${note.keyring}”.` : note.lock ? '' : 'It is an ordinary note again.');
  }

  /** `:keyring NAME`: make a keyring, which locks the notes tagged with its name. */
  async function newKeyring(name) {
    if (dialogEl.open) return;
    name = name.trim();
    if (!name) return setMessage('Name the keyring: :keyring NAME');
    if (!(await save())) return;
    const made = await askKeyring(dialogEl, name, ({ password }) => call('keyring_new', { title: name, password }));
    if (!made) return;
    void refreshSidebar();
    await openNote(made.done.title);
    setMessage(`Tag a note “${made.done.title}” to lock it with this keyring. It is unlocked until you lock it, or for ten minutes with nothing done.`);
  }

  /** The note on the page, as it is now. */
  const snapshot = (revision = null) => ({ id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: [...note.tags], fields: note.fields.map((f) => ({ ...f })), revision });

  /** A note that is not in the vault yet, with nothing in it. */
  const blankNote = (title = '') => ({ id: crypto.randomUUID(), title, content_type: noteType(), media: false, content: '', tags: [], fields: [] });

  /** The page in view mode, drawn again: how every way back to the view ends. */
  async function showInView({ sidebar: refreshList = true } = {}) {
    mode = 'view';
    writeOn.giveUp();
    dictation.giveUp();
    if (wysiwyg) setWysiwyg(false);
    setEditable(false);
    if (document.activeElement && document.activeElement !== panes?.frame()) document.activeElement.blur(); // the other pane keeps the keyboard
    doubleEsc.reset();
    setMessage('');
    // the editor stays in front until the page behind it is drawn, and the page is where the editor was in the text
    const from = editEl.hidden ? null : editEl.scrollTop;
    editEl.classList.add('in-front');
    viewEl.hidden = false;
    try {
      await paintView();
    } finally {
      editEl.classList.remove('in-front');
      if (mode === 'view') {
        editEl.hidden = true;
        if (from !== null) viewEl.scrollTop = from;
      }
    }
    paintModeline();
    if (refreshList && !capture) await refreshSidebar();
  }

  // A task box in the page ticks itself in the text of the note it belongs to, which is saved
  // like any edit. A bound control saves the one property it shows. Then the page is redrawn.
  viewEl.addEventListener('input', (e) => {
    if (e.target.tagName !== 'INPUT' || e.target.type !== 'range') return;
    const readout = e.target.nextElementSibling;
    if (!readout || readout.tagName !== 'SPAN') return;
    const suffix = /(^|\.)size$/.test(e.target.dataset.bind || '') || readout.textContent.endsWith('px') ? 'px' : '';
    readout.textContent = `${e.target.value}${suffix}`;
  });

  // the bar of a chat has bound controls too
  const onBoundChange = (e) => {
    const task = taskOf(e.target.dataset);
    const bound = !task && e.target.dataset && bindingOf(e.target.dataset);
    if ((!task && !bound) || e.target.readOnly || e.target.disabled) return;
    // the browser's own checks (an email's shape, a pattern, a required value) come first
    if (bound && e.target.checkValidity && !e.target.checkValidity()) {
      e.target.reportValidity();
      return;
    }
    // what the reader chose, read now: by the time the queue gets to it the control may have moved on
    const done = e.target.checked;
    const control = bound ? { type: e.target.type, checked: e.target.checked, value: e.target.value } : null;
    // a change in a chat's bar leaves its page as it is, with what is being typed in its box, and does not wait for an answer
    // that is being written
    const inSide = chatSide.el.contains(e.target);
    const change = () => applyChange({ task, bound, done, control, inSide });
    if (inSide && turnHere()) change().catch((err) => setMessage(String(err)));
    else enqueue(change);
  };
  viewEl.addEventListener('change', onBoundChange);
  panel.addEventListener('change', onBoundChange);

  async function applyChange({ task, bound, done, control, inSide }) {
    // the bar is beside a note being read, which holds nothing unsaved; saving it would undo an answer being written
    if ((task || bound).noteId === note.id && !inSide) {
      syncFromEditor();
      if (!(await save())) return;
    }
    try {
      const saved = task
        ? task.field
          ? await call('set_field_task', { noteId: task.noteId, field: task.field, at: task.at, done })
          : await call('set_task', { noteId: task.noteId, at: task.at, done })
        : await call('set_bound', { noteId: bound.noteId, prop: bound.prop, control });
      if (saved.id === note.id) applySaved(saved);
      else appliedSetting(saved);
      setMessage('');
    } catch (err) {
      setMessage(String(err));
    }
    if (inSide && isLlmNote()) void paintChatSide();
    else await paintView();
    paintModeline();
    void refreshSidebar();
  }

  /** Have the model of a chat title it. Not in the queue: it takes a while, and the page is not waiting for it. */
  async function titleChat(id) {
    setMessage('');
    const was = note.title;
    let titled;
    try {
      titled = await call('chat_title', { noteId: id });
    } catch (e) {
      return setMessage(String(e));
    }
    await enqueue(async () => {
      if (note.id === id && mode === 'view') {
        // read again: an answer may have been written meanwhile
        const fresh = await call('get_note', { id });
        if (fresh && note.id === id) applySaved(fresh);
        paintHeaderTitle();
        void paintChatSide();
      } else if (note.id === id) {
        // it is being edited: the title is all that changed, unless another is being typed
        if (note.title === was) {
          note.title = titled.title;
          titleInput.value = titled.title;
        }
      }
      paintModeline();
      await refreshSidebar();
    });
  }

  // choose the file of the model a chat asks, or new chats do; the backend makes its note
  async function chooseModel(templateId) {
    const path = await openDialog({ title: 'Choose a model', multiple: false, filters: [{ name: 'GGUF model', extensions: ['gguf'] }] });
    if (!path) return;
    if (templateId === note.id) {
      syncFromEditor();
      if (!(await save())) return;
    }
    const saved = await call('set_chat_model', { noteId: templateId, path });
    if (saved.id === note.id) {
      applySaved(saved);
      await paintView();
    }
    setMessage('');
    await refreshSidebar();
  }

  const setMessage = (text) => {
    message.textContent = text;
  };

  // Every way into the page that does more than one thing (a menu item, a click on a note, a
  // command, leaving the editor, ticking a box) runs through this queue, one after the other,
  // so two of them never act on a half-changed page. A failure is shown and the next still runs.
  let queue = Promise.resolve();
  function enqueue(action) {
    queue = queue.then(action).catch((e) => { setMessage(String(e)); return false; });
    return queue;
  }

  /**
   * New Note, as its turn in the queue comes: the note on the page is saved first. Until the blank one takes its place,
   * nothing typed is taken, as it would be written in the note being left: a title for the new note would retitle the old.
   */
  function startNote() {
    const wrote = editEl.contains(document.activeElement) ? document.activeElement : null;
    editEl.inert = true;
    return enqueue(newNote).finally(() => {
      if (!editEl.inert) return;
      editEl.inert = false; // it was not saved, and is still the note on the page: go on writing in it
      wrote?.focus();
    });
  }

  // ---- modeline -----------------------------------------------------------
  const paintModeline = createModeline({
    host: modeline,
    refresh: () => paintChatHeader(),
    getState: () => ({
      note,
      mode,
      vimMode,
      wysiwyg,
      scratch,
      vaultName: vaultPath ? vaultPath.split(/[\\/]/).pop() : (scratch ? 'scratch' : ''),
      view,
      stage,
      stageEl,
      viewEl,
      side: hasChatSide() ? (chatSide.folded() ? 'folded' : 'open') : null,
    }),
    onSettings: () => {
      chatSide.toggle();
      paintModeline();
    },
    onToggleMode: () => {
      if (stage.current) return;
      if (mode === 'edit') enqueue(() => exitEdit());
      else enqueue(() => editNote());
    },
    onSave: () => enqueue(async () => (scratch ? openSaveAs() : save())),
    onScrollToggle: () => {
      const scroller = stage.current ? stageEl : mode === 'view' ? viewEl : null;
      if (!scroller) return;
      const atTop = scroller.scrollTop <= 4;
      scroller.scrollTo({ top: atTop ? scroller.scrollHeight : 0, behavior: 'smooth' });
    },
  });

  // ---- title, type, tags --------------------------------------------------
  typeSelect.addEventListener('change', () => {
    note.content_type = typeSelect.value;
    toolbar.hidden = !isMarkupType(note.content_type);
    sourceButton.hidden = note.content_type !== RANA;
    setLanguage();
  });

  titleInput.addEventListener('input', () => {
    note.title = titleInput.value;
    paintModeline();
  });

  // any change in the editor's form: a title, a type, a tag, a field (the text itself is told by the editor, below)
  editEl.addEventListener('input', () => scheduleAutosave());
  editEl.addEventListener('change', () => scheduleAutosave());
  editEl.addEventListener('click', (e) => { if (e.target.closest && e.target.closest('button')) scheduleAutosave(); });

  // ---- fields -------------------------------------------------------------
  const fieldsEditor = createFieldsEditor({
    el: fieldsEl,
    note,
    toast: (text, opts) => paintModeline.toast(text, opts),
    clearToast: (t) => paintModeline.clearToast(t),
  });
  const paintFields = () => fieldsEditor.paint();

  // ---- toolbar ------------------------------------------------------------
  const { toolbarButton } = buildEditToolbar(toolbar, () => view);
  // the lock, open, where the page's header has it closed
  const lockButton = el('button', '', { type: 'button', className: 'note-header-btn note-edit-lock', title: 'Unlocked: you are editing. Click to save and lock (Esc Esc)', ariaLabel: 'Save and lock' });
  lockButton.append(icon('lock-simple-open'));
  lockButton.addEventListener('mousedown', (e) => e.preventDefault());
  lockButton.addEventListener('click', () => enqueue(toggleLock));
  // beside it, the way to the text the note is written in; the page's header has the same two
  const sourceButton = el('button', '', { type: 'button', className: 'note-header-btn note-source', ariaLabel: 'Plain Rana text', ariaPressed: 'false' });
  sourceButton.append(icon('code'));
  sourceButton.addEventListener('mousedown', (e) => e.preventDefault());
  sourceButton.addEventListener('click', () => enqueue(toggleSource));
  const splitButton = el('button', '', { type: 'button', className: 'note-header-btn note-split-toggle', ariaLabel: 'Side by Side' });
  splitButton.append(icon('columns'));
  splitButton.addEventListener('mousedown', (e) => e.preventDefault());
  splitButton.addEventListener('click', () => toggleSplit());
  editHead.append(lockButton, sourceButton, splitButton);
  function paintSplit() {
    const on = inSplit();
    noteHeader.setSplit(!capture, on);
    splitButton.setAttribute('aria-pressed', String(on));
    splitButton.title = on ? 'Close the other pane (:only)' : 'Side by Side: a second pane (:vsp)';
  }
  paintSplit();

  // What is selected in the page as it is read, found in the note's own text (Extract cuts it from there). The page is
  // drawn from the text by the backend and keeps no map back, so the selection is matched by its words: the nth time
  // they are on the page is the nth time they are in the text, with the marks of the markup allowed between letters and
  // any space for any other. When that is not so (the counts differ and it is not alone, or it runs over a block) there
  // is no range, and so no Extract. The page is never edited.
  function readSelectionRange() {
    if (mode !== 'view' || capture || note.lock || note.media || !isMarkupType(note.content_type)) return null;
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount) return null;
    const r = sel.getRangeAt(0);
    if (!bodyEl.contains(r.commonAncestorContainer)) return null;
    const raw = sel.toString();
    const text = raw.trim();
    if (!text || /\n\s*\n/.test(text)) return null; // over a blank line it is more than one block
    const upTo = document.createRange();
    upTo.selectNodeContents(bodyEl);
    upTo.setEnd(r.startContainer, r.startOffset);
    const at = upTo.toString().length + (raw.length - raw.trimStart().length);
    const all = document.createRange();
    all.selectNodeContents(bodyEl);
    // the words, with any run of space for any other; in the text the marks of the markup may stand between letters
    // (a selection across **bold**, a link, a line that was wrapped)
    const marks = '(?:\\*\\*|__|\\*|_|~|`|\\[\\[|\\]\\]|</?[a-zA-Z][^>\\n]*>)*';
    const build = (between) => new RegExp([...text].map((c) => (/\s/.test(c) ? '\\s+' : c.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))).join(between), 'g');
    const found = (re, hay) => [...hay.matchAll(re)].filter((m) => m[0].length);
    const onPage = found(build(''), all.toString());
    const inText = found(build(marks), note.content);
    // the nth time on the page is the nth in the text; when the two do not count alike, only a lone one in the text is sure
    const m = onPage.length === inText.length ? inText[onPage.filter((x) => x.index < at).length] : inText.length === 1 ? inText[0] : undefined;
    return m ? { from: m.index, to: m.index + m[0].length } : null;
  }

  /** The note's text was changed under the page: save it and draw the page again. */
  async function rewritten() {
    syncFromEditor();
    if (!(await save())) return;
    await paintView();
    paintModeline();
    void refreshSidebar();
  }

  // Extract: the selection becomes a note of its own (in a modal, tagged with this note), and is replaced here
  // by a transclusion of it. Only the new note is saved; this one is saved as it always is.
  // `loose` is selected text that could not be found in the source: it is made into a note, and the source is left alone.
  async function extract(kind = 'transclude', range = null, loose = '') {
    if (range && !view) makeEditor(); // read, not written: the editor holds the text to cut from
    if (!loose && (!view || dialogEl.open)) return;
    if (loose && dialogEl.open) return;
    const { from, to } = range ?? (view ? view.state.selection.main : { from: 0, to: 0 });
    const text = loose || view.state.sliceDoc(from, to);
    if (note.lock) return void paintModeline.toast('What is extracted would not be locked.');
    if (!text.trim()) return void paintModeline.toast('Select some text to extract.');
    syncFromEditor();
    let source;
    try {
      source = await call('note_label', { id: note.id, title: note.title });
    } catch (e) {
      return setMessage(String(e));
    }
    openExtract(dialogEl, {
      text,
      contentType: note.content_type,
      source,
      commit: (n) => call('save_note', { note: n }),
      done: (title) => {
        if (loose) return void refreshSidebar(); // nothing to replace: the selection was not found in the source
        const insert = kind === 'link' ? `[[${title}]]` : transcludeOf(title);
        view.dispatch({ changes: { from, to, insert }, selection: { anchor: from + insert.length } });
        if (mode === 'view') enqueue(() => rewritten()); // read, not written: this note is saved and drawn again
        else view.focus();
        void refreshSidebar();
      },
    });
  }
  const extractButton = el('button', '', { type: 'button', ariaLabel: 'Extract', title: 'Move the selected text into a new note, and transclude it here' });
  extractButton.addEventListener('mousedown', (e) => e.preventDefault()); // keep the editor's selection
  extractButton.addEventListener('click', () => enqueue(extract));
  extractButton.append(icon('hand-withdraw'));
  if (!capture) toolbar.append(extractButton);

  // ---- saving -------------------------------------------------------------
  function syncFromEditor() {
    if (view) note.content = view.state.doc.toString();
  }

  function isBlank() {
    // a day's journal nobody has written in is not worth a row either
    const untouched = prefab && sameNote(note, { ...prefab, content_type: note.content_type });
    const asBegun = begun && sameNote(note, { ...begun.note, content_type: note.content_type });
    return untouched || asBegun || isBlankDraft(note, promise);
  }

  /** The text a save is refused with when the note is not the one the page read (`CHANGED_SINCE` in note/mod.rs). */
  const CHANGED_SINCE = /was changed since it was opened/;

  /** Save what the page holds of the note over the one it read, and give it as it was saved. */
  async function saveOver() {
    const sent = snapshot();
    const { revision, ...fields } = sent;
    const saved = await call('save_note', { note: fields, base: base?.revision ?? null });
    return { ...sent, ...saved };
  }

  /**
   * The note was changed elsewhere since the page read it: put that change together with the page's, and save both. What
   * both changed is asked about. Gives what was saved, or null when the note was left unsaved.
   */
  async function saveTogether() {
    const id = note.id;
    const theirs = await call('get_note', { id });
    if (!theirs || note.id !== id) return null;
    if ((theirs.lock ?? null) !== note.lock) {
      setMessage('Not saved: this note was locked or unlocked elsewhere since it was opened.');
      return null;
    }
    syncFromEditor();
    const { note: merged, conflicts } = mergeNotes(base, snapshot(), theirs);
    if (conflicts.length) {
      const answer = dialogEl.open ? null : await conflictDialog(conflicts, !note.lock); // a copy would not be locked
      if (!answer) {
        setMessage('Not saved: this note was changed elsewhere since it was opened.');
        return null;
      }
      if (answer === 'copy') {
        const copy = { ...snapshot(), id: crypto.randomUUID() };
        delete copy.revision;
        copy.title = await freeTitle(`${copy.title.trim() || 'Note'}/mine`);
        await call('save_note', { note: copy, base: null });
        putOnPage(theirs, { saved: true, keepCursor: true });
        if (mode === 'edit') {
          if (!note.media) typeSelect.value = note.content_type;
          tags.paint();
          paintFields();
        }
        void refreshSidebar();
        return { ...snapshot(theirs.revision), copied: copy.title };
      }
    }
    putOnPage({ ...theirs, ...merged, media: note.media }, { saved: true, keepCursor: true });
    if (mode === 'edit') {
      if (!note.media) typeSelect.value = note.content_type;
      tags.paint();
      paintFields();
    }
    base = { ...theirs };
    return saveOver();
  }

  /** `title`, or the first of `title/1`, `title/2`... that no note has. */
  async function freeTitle(title) {
    const taken = new Set((await call('list_notes')).map((n) => n.title));
    let free = title;
    for (let n = 1; taken.has(free); n++) free = `${title}/${n}`;
    return free;
  }

  // ---- autosave -----------------------------------------------------------
  // What is written in the editor is kept a moment after the last change, so that a crash or a quit does not take it. It is
  // a save like any other, but it asks nothing and moves nothing under the writer's hands: a note whose title is being
  // changed (a rename rewrites links, and the text) waits for the writer to leave, and so does one that was changed
  // elsewhere (that is put together, and asked about, when the writer leaves).
  const AUTOSAVE_MS = 1500;
  let autosaveTimer = 0;
  function scheduleAutosave() {
    if (capture || mode !== 'edit') return;
    clearTimeout(autosaveTimer);
    autosaveTimer = setTimeout(() => enqueue(autosave), AUTOSAVE_MS);
  }
  async function autosave() {
    if (mode !== 'edit' || dialogEl.open || savingCapture || view?.composing) return;
    syncFromEditor();
    if (note.keyring) return; // taking a note out of its keyring is asked about, and not in the middle of writing
    if (note.id === SETTINGS_ID || note.title === SETTINGS_TITLE) return; // saving settings applies them: not half written
    const title = note.title.trim();
    if (everSaved ? title !== (base?.title ?? '').trim() : !title || onlyPath() || document.activeElement === titleInput) return;
    await save({ auto: true });
  }

  /** Save the note; a blank note that was never saved is not worth a row, and one with nothing changed is not saved again. */
  async function save({ auto = false } = {}) {
    clearTimeout(autosaveTimer);
    // what is typed in the tag box and the new field row, and not yet confirmed, is part of the note; not while writing, when
    // it would take the box from under the writer
    if (!auto && mode === 'edit') {
      tags.commit();
      fieldsEditor.commit();
    }
    syncFromEditor();
    if (!everSaved && isBlank()) return true; // nothing was written: there is nothing to keep
    // nor has a chat that is being answered: the backend has written the post since the page read it
    if (everSaved && mode === 'view' && turnHere()) return true;
    // a REPL note that is only being viewed has nothing of the page's to save: its log is written by the backend, and a
    // chat may have added to it since the page last read it, which saving what the page holds would undo
    if (everSaved && mode === 'view' && note.content_type === 'vnd.note-repl') return true;
    if (everSaved && base && sameNote(note, base)) {
      setMessage('');
      return true;
    }
    // losing its keyring's tag takes a note out of the keyring, and it is encrypted no more: asked, as Remove Lock is
    if (note.keyring && note.lock === 'open' && !note.tags.includes(note.keyring)) {
      const name = note.title ? `“${note.title}”` : 'this note';
      if (!(await confirmDialog(`Take ${name} out of the keyring “${note.keyring}”?`, 'It becomes an ordinary note: searches, scripts and exports see what it says.', 'Take it out'))) return false;
    }
    if (onlyPath()) note.title = titleInput.value = await freeTitle(`${note.title.trimEnd()}${/\s$/.test(begun.note.title) ? ' ' : ''}Note`);
    cleanOwnTitle(auto);
    captionFromTitle();
    try {
      let saved;
      try {
        saved = await saveOver();
      } catch (e) {
        if (!CHANGED_SINCE.test(String(e))) throw e;
        if (auto) return false;
        saved = await saveTogether();
        if (!saved) return false;
      }
      everSaved = true;
      const wasTitled = everSavedTitle(base);
      base = saved;
      promise = null;
      begun = null;
      prefab = null;
      setMessage(saved.copied ? `Yours was kept as “${saved.copied}”.` : '');
      // a note saved with no title is given one (`Note`, `Note/1`, ...): show the name it has
      if (saved.title && saved.title !== note.title.trim()) {
        note.title = saved.title;
        titleInput.value = saved.title;
      }
      void refreshSidebar(); // a new note, or a new title, changes the list
      if (wasTitled && saved.title && saved.title !== wasTitled) await renameChildren(wasTitled, saved.title);
      // a rename can rewrite links inside this note's own fields
      const savedFields = saved.fields.map(fieldShape);
      if (JSON.stringify(savedFields) !== JSON.stringify(note.fields.filter((f) => f.name.trim()).map(fieldShape))) {
        note.fields = savedFields;
        if (mode === 'edit') paintFields();
      }
      if (saved.content !== note.content) {
        // a rename rewrote a link in this note's own text
        note.content = saved.content;
        setEditorText(note.content, { keepCursor: true });
      }
      appliedSetting(note);
      // its tags may have put it in a keyring, or taken it out of one
      if (note.keyring || note.tags.length) await refreshLock();
      if (note.lock === 'open' && keepsPage(note)) draw(note.id);
      return true;
    } catch (e) {
      setMessage(String(e));
      return false;
    }
  }

  /** The title a saved note had before this save (none for a new one). */
  const everSavedTitle = (b) => (b?.title ?? '').trim() || '';

  /**
   * Only when the Notes tab shows a tree (a delimiter is chosen): the notes under the one renamed follow it. A child is a
   * title that is the old one, then the delimiter (spaces around it allowed), then more; it keeps that rest as it is and takes
   * the new title in front. A note given a title under its own (`A` to `A/B`) leaves them where they are: the branch has not
   * moved, the note has gone into it, and `A/C` is its sibling. Locked notes and a child whose new title is already taken are
   * left, and said so.
   */
  async function renameChildren(oldTitle, newTitle) {
    const delimiter = loadSidebarState(ui).notesDelimiter;
    if (!delimiter || capture) return;
    const old = oldTitle.trim();
    const fresh = newTitle.trim();
    if (isUnder(fresh, old, delimiter)) return;
    let all;
    try {
      all = await call('list_notes');
    } catch {
      return;
    }
    const taken = new Set(all.map((n) => n.title));
    const kids = all.filter((n) => !n.locked && !n.media && n.id !== note.id && isUnder(n.title, old, delimiter));
    // the longest first, so that a child is never renamed to the title of one still to come
    kids.sort((a, b) => b.title.length - a.title.length);
    let renamed = 0;
    const left = [];
    for (const k of kids) {
      const title = cleanTitle(fresh + k.title.slice(old.length), delimiter, titleSpacing());
      if (taken.has(title)) {
        left.push(k.title);
        continue;
      }
      try {
        const n = await call('get_note', { id: k.id });
        if (!n || n.lock === 'locked' || n.title !== k.title) {
          left.push(k.title);
          continue;
        }
        await call('save_note', { note: { id: n.id, title, content: n.content, content_type: n.content_type, tags: n.tags, fields: (n.fields ?? []).map(fieldShape) }, base: n.revision });
        taken.delete(k.title);
        taken.add(title);
        renamed++;
      } catch {
        left.push(k.title);
      }
    }
    if (renamed) void refreshSidebar();
    if (renamed || left.length) {
      setMessage(`${renamed ? `Renamed ${renamed} note${renamed === 1 ? '' : 's'} under it. ` : ''}${left.length ? `Not renamed (locked, or the new title is taken): ${left.join(', ')}.` : ''}`.trim());
    }
  }

  /**
   * While the tree splits titles at `/` or `-`, a note's title is saved written one way around it (title-spacing.js). Not
   * the app's own notes, a locked one, or an image's; nor while the title is being typed, by an autosave.
   */
  function cleanOwnTitle(auto) {
    const delimiter = loadSidebarState(ui).notesDelimiter;
    if (capture || !CLEANED_DELIMITERS.includes(delimiter)) return;
    if (note.media || note.lock === 'locked' || note.id.startsWith('builtin:') || note.fields.some((f) => f.name === 'coqui:system')) return;
    if (auto && document.activeElement === titleInput) return;
    const title = note.title.trim();
    const clean = cleanTitle(title, delimiter, titleSpacing());
    if (clean === title) return;
    note.title = clean;
    titleInput.value = clean;
  }

  /** Whether a New Tagged Note has no name yet: its title is only the path it is under. */
  const onlyPath = () => Boolean(begun?.delimiter) && note.title.trim() === begun.note.title.trim();

  /**
   * The caption of a New Tagged Note under a path is the last part of its title, unless it has one of its own. One that is
   * the last part of a title follows it when the note is renamed.
   */
  function captionFromTitle() {
    if (capture) return;
    const field = note.fields.find((f) => f.name.trim() === 'caption');
    const had = field?.text.trim() ?? '';
    let caption = null;
    if (!everSaved) {
      if (begun?.delimiter && !had) caption = lastPart(note.title, begun.delimiter);
    } else if (had && base && base.title !== note.title) {
      const { notesDelimiter } = loadSidebarState(ui);
      if (had === lastPart(base.title ?? '', notesDelimiter)) caption = lastPart(note.title, notesDelimiter);
    }
    if (!caption || caption === had) return;
    if (field) field.text = caption;
    else note.fields.push(fieldShape({ name: 'caption', text: caption }));
    if (mode === 'edit' && !fieldsEl.contains(document.activeElement)) paintFields();
  }

  /**
   * Every title in the tree written one way around `delimiter`, after asking: picking `/` or `-`, or the spacing in
   * Settings, renames the notes whose titles are not. Links to them are rewritten as by any rename. The note on the page
   * is left when it has changes not saved (its title is cleaned when it is saved), and read again when it was renamed.
   */
  async function cleanUpTitles(delimiter) {
    if (capture || !CLEANED_DELIMITERS.includes(delimiter)) return;
    const spacing = titleSpacing();
    let listed;
    try {
      listed = await call('notes_panel_list', { sort: 'title', desc: false, system: false });
    } catch {
      return;
    }
    syncFromEditor();
    const unsaved = !everSaved || !base || !sameNote(note, base);
    const { renames, taken } = titleCleanups(listed, delimiter, spacing);
    const plan = renames.filter((r) => !(unsaved && r.id === note.id));
    if (!plan.length) return;
    const shown = plan.slice(0, 3).map((r) => `“${r.from}” → “${r.to}”`).join(', ');
    const more = plan.length > 3 ? `, and ${plan.length - 3} more` : '';
    const way = spacing === 'spaced' ? `“a ${delimiter} b”` : `“a${delimiter}b”`;
    const many = `${plan.length} title${plan.length === 1 ? '' : 's'}`;
    if (!(await confirmDialog(`Clean up ${many}?`, `Titles are written ${way} around ${delimiter}: ${shown}${more}. Links to them are rewritten. This cannot be undone.`, 'Clean up'))) return;
    let renamed = 0;
    const left = [...taken];
    for (const r of plan) {
      try {
        const n = await call('get_note', { id: r.id });
        if (!n || n.lock === 'locked' || n.title !== r.from) {
          left.push(r.from);
          continue;
        }
        await call('save_note', { note: { id: n.id, title: r.to, content: n.content, content_type: n.content_type, tags: n.tags, fields: (n.fields ?? []).map(fieldShape) }, base: n.revision });
        renamed++;
      } catch {
        left.push(r.from);
      }
    }
    // the note on the page may have been renamed, or had a link in it rewritten: read it again unless it has changes
    if (renamed && !unsaved && !stage.current) {
      const n = await call('get_note', { id: note.id }).catch(() => null);
      if (n && n.revision !== base.revision) await showLoaded(n);
    }
    if (renamed) void refreshSidebar();
    setMessage(`${renamed ? `Cleaned up ${renamed} title${renamed === 1 ? '' : 's'}. ` : ''}${left.length ? `Left as they are (the clean title is taken, or the note changed): ${left.join(', ')}.` : ''}`.trim());
  }

  // ---- view and edit ------------------------------------------------------
  /** What a drawn page needs once it is in the document. */
  function decorate(target) {
    scopeMedia(target);
    renderMath(target, katex.render);
    highlightBlocks(target);
    renderCharts(target);
    if (capture) {
      for (const input of target.querySelectorAll('input, select, textarea, button')) input.disabled = true;
      return;
    } // preview draws the same page; persistent controls act from the main app
    addImportButtons(target, (noteId, at) => enqueue(() => importImage(noteId, at)));
    addImageThumbs(target, call);
    addBakeButtons(target, (noteId, at) => enqueue(() => bakeScript(noteId, at)));
    addLogInputs(target, {
      onEntry: (noteId, text, finished) => enqueue(() => logEntry(noteId, 'log_entry', { noteId, text }, finished)),
      onEdit: (edit, finished) => enqueue(() => logEntry(edit.noteId, 'set_log_entry', edit, finished)),
      readEntry: readLogEntry,
      call,
      liveOptions,
    });
    wireUiWidgets(target);
    wireCalendars(target, {
      getNote: () => ({ ...note, everSaved }),
      call,
      decorate,
      setMessage,
      dialogEl,
      refreshSidebar,
    });
  }

  /** The text of an entry of an interstitial log, to edit it; null when it is not there. */
  async function readLogEntry(noteId, field) {
    try {
      const entry = (await call('get_note', { id: noteId }))?.fields.find((f) => f.name === field);
      if (entry) return entry.text;
      setMessage('That entry is gone.');
    } catch (e) {
      setMessage(String(e));
    }
    return null;
  }

  /**
   * Enter in an interstitial log: the backend files a new entry under the current minute (`log_entry`), or writes one again
   * (`set_log_entry`); this page follows. What could not be kept stays in its editor.
   */
  async function logEntry(noteId, command, args, finished) {
    if (noteId === note.id) {
      prefab = null; // the day has something in it now
      syncFromEditor();
      if (!(await save())) return;
    }
    try {
      const changed = await call(command, args);
      finished();
      if (changed.id === note.id) applySaved(changed);
      setMessage('');
    } catch (e) {
      setMessage(String(e));
    }
    await paintView();
    paintModeline();
    focusLogInput(viewEl);
    void refreshSidebar();
  }

  /** The button on a draft script: the backend writes the text it made into the note under it; this page follows. */
  async function bakeScript(noteId, at) {
    if (noteId === note.id) {
      syncFromEditor();
      if (!(await save())) return;
    }
    let changed;
    try {
      changed = await call('bake_script', { noteId, at });
    } catch (e) {
      return setMessage(String(e));
    }
    setMessage('');
    if (changed.id === note.id) applySaved(changed);
    await paintView();
    void refreshSidebar();
  }

  /** The button over an image of a file: the backend makes the image a note and rewrites the tag; this page follows. */
  async function importImage(noteId, at) {
    let changed;
    try {
      changed = await call('import_image', { noteId, at });
    } catch (e) {
      return setMessage(String(e));
    }
    setMessage('');
    if (changed.id === note.id) applySaved(changed);
    await paintView();
    void refreshSidebar();
  }

  // The stage: a file picked in the Files tab, shown where the note is. It is not a note (nothing of `note` is touched);
  // the note stays as it was underneath, and comes back when the stage is let go.
  const stage = createStage({
    stageEl,
    viewEl,
    editEl,
    isDialogOpen: () => dialogEl.open,
    getMode: () => mode,
    enqueue,
    call,
    decorate,
    onLinkClick,
    syncAndSave: async () => {
      syncFromEditor();
      return save();
    },
    showLoaded,
    openById,
    refreshSidebar,
    paintModeline,
    setMessage,
  });

  const paintHeaderTitle = () => noteHeader.setTitle(note.title.trim(), noteIcon(note));

  /**
   * An image of a keyring that is locked stands in the page as the box to unlock the keyring there (design/KEYRING.design.md):
   * its name, the keyring's, and the password. Unlocked, the page is drawn again, with the image.
   */
  async function unlockInPlace(ticket) {
    for (const mark of [...bodyEl.querySelectorAll('img[data-locked-note]')]) {
      const id = mark.dataset.lockedNote;
      const n = await call('get_note', { id }).catch(() => null);
      if (ticket !== paintTicket) return; // a newer paint has started
      if (!n || n.lock !== 'locked' || !mark.isConnected) continue;
      mark.replaceWith(buildInlineUnlock({
        title: n.title,
        keyring: n.keyring,
        unlock: async (password) => {
          const opened = await call('lock_open', { noteId: id, password });
          locks.opened(opened.id);
          enqueue(() => paintView());
        },
      }));
    }
  }

  let paintTicket = 0;
  let shownNote = null; // the note the page was last drawn of
  async function paintView() {
    const ticket = ++paintTicket;
    headerEl.querySelector('.note-open')?.remove();
    if (note.lock === 'open') headerEl.append(buildOpenBar(() => enqueue(lockNow)));
    try {
      if (note.lock === 'locked') bodyEl.replaceChildren(buildUnlock(openLocked));
      else {
        const asked = performance.now();
        const html = await call('render', { content: note.content, contentType: note.content_type, noteId: note.id, ...(capture ? { draft: snapshot() } : {}) });
        // read before the page is drawn, so the two are drawn at once
        const news = !capture && isNews(note) ? await call('headlines').catch(() => []) : null;
        if (ticket !== paintTicket) return; // a newer paint has started; this answer is old
        const drawing = performance.now();
        const drafts = shownNote === note.id ? logDrafts(bodyEl) : []; // an entry being written outlives the page it is on
        bodyEl.innerHTML = html;
        decorate(bodyEl);
        restoreLogDrafts(bodyEl, drafts);
        if (news) {
          bodyEl.append(headlinesOf(news));
          void freshHeadlines(ticket, news.length === 0);
        }
        void unlockInPlace(ticket);
        // how long showing it took here, and in all, for Settings ▸ Vault ▸ Performance (perf.rs); never waited for
        const done = performance.now();
        call('performance_shown', { drawUs: Math.round((done - drawing) * 1000), totalUs: Math.round((done - asked) * 1000) }).catch(() => {});
      }
      bodyEl.append(...chat.turnBoxes());
    } catch (e) {
      if (ticket !== paintTicket) return;
      bodyEl.textContent = '';
      setMessage(String(e));
    }
    const isMedia = Boolean(note.media && note.lock !== 'locked');
    viewEl.classList.toggle('media-note', isMedia);
    viewEl.classList.remove('media-expanded');
    if (isMedia) {
      const img = bodyEl.querySelector('img');
      if (img) {
        img.tabIndex = 0;
        img.setAttribute('role', 'button');
        img.title = 'Click to view actual size';
        const toggle = () => {
          const expanded = viewEl.classList.toggle('media-expanded');
          img.title = expanded ? 'Click to fit to window' : 'Click to view actual size';
          if (!expanded) {
            viewEl.scrollTop = 0;
            viewEl.scrollLeft = 0;
          }
        };
        img.addEventListener('click', toggle);
        img.addEventListener('keydown', (e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            toggle();
          }
        });
      }
    }
    paintLlmComposer();
    shownNote = note.id;
    noteHeader.paint(note.id);
    noteHeader.setCanUnlock(!isAppsOwn(note) && note.lock !== 'locked' && !capture && !isReplNote(), note.content_type === RANA && !note.media);
    paintHeaderTitle();
    paintChatHeader();
    void paintChatSide();
    paintReplComposer();
    paintFeedBar();
    void paintModelBar();
    void paintMeta();
    if (mode === 'view' && !viewEl.hidden && !stage.current) {
      const active = document.activeElement;
      const inAppInput = active && active !== document.body && !viewEl.contains(active) && !active.closest('aside');
      if (!inAppInput && isFocused()) focusLogInput(viewEl);
    }
  }

  const headlinesOf = (news) => buildHeadlines(news, {
    onKeep: (id) => call('keep_headline', { id }).then(() => { void refreshSidebar(); return true; }, (e) => { setMessage(String(e)); return false; }),
    onOpen: (id) => enqueue(() => openById(id)),
  });

  /** News is open: the feeds whose time has come are asked. What is new is drawn only if no line is being read, or there
   *  were none; otherwise it is there the next time News is opened. */
  async function freshHeadlines(ticket, none) {
    if (mode !== 'view' || !(await call('fetch_headlines').catch(() => false))) return;
    const news = await call('headlines').catch(() => null);
    const old = bodyEl.querySelector('.headlines');
    if (!news || !old || ticket !== paintTicket || mode !== 'view') return;
    const read = viewEl.scrollTop > 0 || old.matches(':hover') || old.contains(document.activeElement) || !(window.getSelection()?.isCollapsed ?? true);
    if (none || !read) old.replaceWith(headlinesOf(news));
  }

  // A feed note: the bar under it fetches the feed. The backend does the fetching and writes what is new as notes; this page
  // reads the feed note again, which says when it was fetched and how it went.
  function paintFeedBar() {
    footerEl.querySelector('.feed-bar')?.remove();
    if (mode !== 'view' || stage.current || !isFeed(note)) return;
    const id = note.id;
    footerEl.prepend(buildFeedBar(note, () => enqueue(() => refreshFeed()), {
      state: () => call('news_feed', { note: id }).catch(() => null),
      set: (on) => call('set_news_feed', { note: id, on }).catch((e) => { setMessage(String(e)); return null; }),
    }));
  }

  // A model's note: the bar under it says how the model is, and loads it or lets it go. The backend keeps the model; this
  // asks, and asks again when told that one changed (`model:changed`).
  let modelTicket = 0;
  async function paintModelBar() {
    const ticket = ++modelTicket;
    const shown = () => mode === 'view' && !stage.current && isModel(note);
    if (!shown()) {
      footerEl.querySelector('.model-bar')?.remove();
      return;
    }
    const id = note.id;
    let status = null;
    try {
      status = await call('model_status', { noteId: id });
    } catch (e) {
      status = `failed: ${e}`;
    }
    if (ticket !== modelTicket) return;
    footerEl.querySelector('.model-bar')?.remove();
    if (!shown() || note.id !== id) return;
    footerEl.prepend(buildModelBar(status, async (act) => {
      try {
        await call(act === 'load' ? 'model_load' : 'model_unload', { noteId: id });
      } catch (e) {
        setMessage(String(e));
      }
      await paintModelBar();
    }));
  }

  // a chat whose model is not to wait for its first question (`lazy-load: false`) has it loaded when the chat is opened
  let preparedFor = null;
  function prepareModel(isChat) {
    if (!isChat) preparedFor = null;
    else if (preparedFor !== note.id) {
      preparedFor = note.id;
      void call('model_prepare', { noteId: note.id }).catch(() => {});
    }
  }

  async function refreshFeed() {
    const id = note.id;
    setMessage('Fetching…');
    let report = null;
    let failure = null;
    try {
      report = await call('refresh_feed', { note: id });
    } catch (e) {
      failure = String(e);
    }
    const fresh = await call('get_note', { id });
    if (fresh && note.id === id) {
      applySaved(fresh);
      paintFeedBar();
    }
    setMessage(failure ?? report.message);
    void refreshSidebar();
  }

  // A REPL note: its text is the log, and the box under it runs an input (see repl_note.rs).
  const repl = createNoteRepl({
    note,
    getMode: () => mode,
    stage,
    viewEl,
    footerEl,
    call,
    enqueue,
    save,
    syncFromEditor,
    applySaved,
    paintView,
    paintModeline,
    refreshSidebar,
    setMessage,
    showLoaded,
    syncWorking: () => chat.syncWorking(),
  });
  const { isReplNote, paintReplComposer, openRepl } = repl;

  /** Edit ▸ Remove Thought Blocks: take what the model thought out of this chat note, and keep the questions and answers. */
  async function removeThoughts() {
    if (note.content_type !== 'vnd.note-chat') {
      setMessage('Thought blocks are in chat notes, and this is not one.');
      return;
    }
    syncFromEditor();
    const { text, removed } = removeThoughtBlocks(note.content);
    if (!removed) {
      setMessage('There are no thought blocks in this chat.');
      return;
    }
    note.content = text;
    setEditorText(text, { keepCursor: true });
    if (!(await save())) return;
    await paintView();
    paintModeline();
    setMessage(`Removed ${plural(removed, 'thought block')}.`);
  }

  /** Save the note itself: never asks about the vault, whatever File ▸ Save does for a scratch vault. */
  async function saveNote() {
    syncFromEditor();
    if (await save()) setMessage('Saved.');
  }

  /** Copy the note as a new note of its own, under `title`, and show it. Gives null when it did, or why it did not. */
  async function cloneTo(title) {
    if (!(await save())) return message.textContent || 'The note could not be saved first.';
    let id;
    try {
      id = await call('clone_note_command', { id: note.id, title });
    } catch (e) {
      setMessage(String(e));
      return String(e);
    }
    await showLoaded(await call('get_note', { id }));
    void refreshSidebar();
    return null;
  }

  /** File ▸ Clone: a copy under the next free title, `Title/1`, `Title/2`... */
  async function cloneNote() {
    if (!note.title) return setMessage('Save the note under a title before cloning it.');
    const original = note.title;
    // the titles are read once: the first of `Title/1`, `Title/2`... that none has is the copy's
    if (!(await save())) return;
    const taken = new Set((await call('list_notes')).map((n) => n.title));
    let n = 1;
    while (taken.has(`${original}/${n}`)) n++;
    if (!(await cloneTo(`${original}/${n}`))) setMessage(`Cloned ${original}.`);
  }

  /** File ▸ Save Note As: ask for a title, and keep a copy under it. */
  function saveNoteAs() {
    if (dialogEl.open) return;
    const input = el('input', '', { type: 'text', name: 'title', autocomplete: 'off', value: note.title });
    const label = el('label', 'Title: ');
    label.append(input);
    const err = el('p', '', { role: 'alert' });
    const cancel = el('button', 'Cancel', { type: 'button' });
    cancel.addEventListener('click', () => dialogEl.close());
    const form = el('form', '', { method: 'dialog' });
    form.append(el('h2', 'Save note as'), label, err, el('button', 'Save', { type: 'submit' }), ' ', cancel);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const title = input.value.trim();
      if (!title) return void (err.textContent = 'Give the copy a title.');
      dialogEl.close();
      enqueue(() => cloneTo(title));
    });
    dialogEl.replaceChildren(form);
    dialogEl.showModal();
    input.focus();
    input.select();
  }

  /** Edit ▸ Edit Note. */
  function editNote() {
    if (mode !== 'edit' && !isReplNote()) enterEdit();
  }

  /** What is selected in the note being read, if it is on one line. */
  function readSelection() {
    const sel = document.getSelection();
    const text = sel && viewEl.contains(sel.anchorNode) ? sel.toString().trim() : '';
    return text.includes('\n') ? '' : text;
  }

  /**
   * Edit ▸ Find: the editor's search panel, on the replace field when `replace`, looking for the selection when
   * `fromSelection`. A note being read is opened to edit first; a file being viewed is not searched.
   */
  function find({ replace = false, fromSelection = false } = {}) {
    if (stage.current) return;
    const search = fromSelection ? (mode === 'edit' && view ? selectedText(view) : readSelection()) : '';
    editNote();
    if (mode !== 'edit' || !view || note.media) return;
    openFind(view, { replace, search });
  }

  /** Edit ▸ Find Next and Find Previous: in the editor; a note being read is opened to edit and asks what to find. */
  function findOnward(backwards) {
    if (mode === 'edit' && view && !note.media && !stage.current) findAgain(view, backwards);
    else find();
  }

  /** Edit ▸ Copy Note: the note's text, on the clipboard. */
  async function copyNote() {
    syncFromEditor();
    try {
      await navigator.clipboard.writeText(note.content);
      setMessage('Copied the note.');
    } catch (e) {
      setMessage(`Could not copy: ${e}`);
    }
  }

  // Copy To and Export To, on the right-click menu: the note's text as Markdown, Org or HTML, or the picture of its view
  // as a PNG (note_export.rs). Copy To puts it on the clipboard; Export To asks where the file goes, and writes it there.
  const FORMATS = [['md', 'Markdown', 'markdown-logo'], ['org', 'Org', 'tree-structure'], ['html', 'HTML', 'file-html']];
  /** Only Rana and Markdown have text that converts. */
  const hasText = () => !note.media && ['text/vnd.rana', 'text/markdown'].includes(note.content_type);
  const exportTitle = () => note.title.trim() || 'note';

  /**
   * Where the note's picture is taken, in CSS pixels: what is drawn of it on the screen, with a margin. The view is
   * wider than the text and the note at least as tall as the view, so their boxes are mostly empty page: what is drawn is
   * the lines of text and the boxes that stand out from the page (a background, a border, a picture). The header's bar
   * is the app's, not the note's; the part scrolled out of sight is not on the screen to take.
   */
  function viewArea(margin = 24) {
    const v = viewEl.getBoundingClientRect();
    const { clientWidth: w, clientHeight: h } = document.documentElement;
    const root = viewEl.querySelector(':scope > note') ?? viewEl;
    // the header stays at the top of the view, over what is scrolled under it
    const bar = root.querySelector(':scope > header')?.getBoundingClientRect();
    const clip = { left: Math.max(0, v.left), top: Math.max(0, v.top, bar?.height ? bar.bottom : 0), right: Math.min(w, v.right), bottom: Math.min(h, v.bottom) };
    const seen = { left: Infinity, top: Infinity, right: -Infinity, bottom: -Infinity };
    const take = (r) => {
      if (r.width < 1 || r.height < 1 || r.right <= clip.left || r.left >= clip.right || r.bottom <= clip.top || r.top >= clip.bottom) return;
      seen.left = Math.min(seen.left, r.left);
      seen.top = Math.min(seen.top, r.top);
      seen.right = Math.max(seen.right, r.right);
      seen.bottom = Math.max(seen.bottom, r.bottom);
    };
    const shows = (s) => (s.backgroundColor !== 'rgba(0, 0, 0, 0)' && s.backgroundColor !== 'transparent') || s.backgroundImage !== 'none' || ['Top', 'Right', 'Bottom', 'Left'].some((d) => s[`border${d}Style`] !== 'none' && parseFloat(s[`border${d}Width`]) > 0);
    const line = document.createRange();
    const walk = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
      acceptNode: (n) => (n.nodeType === 1 && n.parentElement === root && n.localName === 'header' ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
    });
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      if (n.nodeType === 3) {
        if (!n.data.trim()) continue;
        line.selectNodeContents(n);
        for (const r of line.getClientRects()) take(r);
      } else if (/^(img|svg|canvas|video|iframe|table|pre|hr|input|select|textarea|button)$/.test(n.localName) || shows(getComputedStyle(n))) {
        take(n.getBoundingClientRect());
      }
    }
    const r = seen.left === Infinity ? clip : {
      left: Math.max(clip.left, seen.left - margin),
      top: Math.max(clip.top, seen.top - margin),
      right: Math.min(clip.right, seen.right + margin),
      bottom: Math.min(clip.bottom, seen.bottom + margin),
    };
    return { x: r.left, y: r.top, width: r.right - r.left, height: r.bottom - r.top };
  }

  /**
   * Take the note's picture with `run(area)`. Meanwhile the footer follows the text, not the foot of the view, so a short
   * note is not a picture of the empty page between them. (Export keeps it so while its dialog is open.)
   */
  async function pictured(run) {
    viewEl.classList.add('pictured');
    try {
      const area = viewArea();
      // the picture is taken of the window: a frame's place in it is added
      const at = pane ? window.frameElement.getBoundingClientRect() : { left: 0, top: 0 };
      return await run({ ...area, x: area.x + at.left, y: area.y + at.top });
    } finally {
      viewEl.classList.remove('pictured');
    }
  }

  /** Copy: what is selected, or the whole note's text when nothing is. */
  async function copyText(picked) {
    if (!picked) return copyNote();
    try {
      await navigator.clipboard.writeText(picked);
      setMessage('Copied.');
    } catch (e) {
      setMessage(`Could not copy: ${e}`);
    }
  }

  /** Copy To ▸ `to` (`md`, `org`, `html` or `png`). */
  async function copyAs(to, label) {
    syncFromEditor();
    try {
      if (to === 'png') await pictured((area) => call('copy_view_png', { area }));
      else await navigator.clipboard.writeText(await call('note_as', { content: note.content, contentType: note.content_type, title: exportTitle(), to }));
      setMessage(`Copied the note as ${label}.`);
    } catch (e) {
      setMessage(`Could not copy: ${e}`);
    }
  }

  /** Export To ▸ `to`: a file the user picks. A locked note is not written out: the file would not be locked. */
  async function exportAs(to, label) {
    if (note.lock) return void paintModeline.toast('What is exported would not be locked.');
    syncFromEditor();
    try {
      const done = to === 'png'
        ? await pictured((area) => call('export_view_png', { title: exportTitle(), area }))
        : await call('export_note', { content: note.content, contentType: note.content_type, title: exportTitle(), to });
      if (done) setMessage(`Exported as ${label} to ${done.path}.`);
    } catch (e) {
      setMessage(`Could not export: ${e}`);
    }
  }

  // A chat note: the box under it sends a post, the answer streams in, and the bar beside it is the chat's settings.
  const chat = createNoteChat({
    note,
    getMode: () => mode,
    getEverSaved: () => everSaved,
    stage,
    viewEl,
    bodyEl,
    footerEl,
    chatSide,
    chatHeader,
    call,
    enqueue,
    save,
    syncFromEditor,
    decorate,
    applySaved,
    paintView,
    paintModeline,
    prepareModel,
    refreshSidebar,
    setMessage,
    replBusy: () => repl.busy(),
  });
  const { isLlmNote, hasChatSide, paintChatSide, paintChatHeader, paintLlmComposer, turnHere } = chat;

  /** The note on screen has been closed: save it, and show a blank one. */
  async function closeNote() {
    syncFromEditor();
    if (!(await save())) return;
    await showBlank();
  }

  // the highlighting follows the note's content type
  const language = new Compartment();
  const editable = new Compartment();
  const setup = new Compartment(); // see setEditorText
  const writing = new Compartment(); // WYSIWYG mode or live mode, when one is on
  let wysiwyg = false;
  let live = true; // live mode: every edit begins in it, and the source button leaves it for the note's plain text

  /** WYSIWYG mode (docs/How WYSIWYG mode works.rana): the blocks that are done are the page, drawn by the backend; the one being written is text. */
  const wysiwygExtension = () =>
    wysiwygMode({
      openBlock: (content) => call('open_block', { content }),
      render: (content) => call('render', { content, contentType: note.content_type, noteId: note.id }),
      decorate: drawnOnly,
    });

  /** A page drawn in the editor is to be read: what the view draws by itself, with its controls off. */
  function drawnOnly(target) {
    scopeMedia(target);
    renderMath(target, katex.render);
    highlightBlocks(target);
    renderCharts(target);
    for (const input of target.querySelectorAll('input, select, textarea, button')) input.disabled = true;
  }

  /** Live mode (docs/How WYSIWYG mode works.rana): the marks of the markup hidden, but where the cursor is. WYSIWYG mode has the editor while it is on. */
  const isLive = () => live;
  const liveOptions = {
    follow: (target) => enqueue(() => followLink(target)),
    show: (content, parts) => call('live_parts', { content, parts, noteId: note.id }),
    about: () => note.id,
    decorate: drawnOnly,
  };
  const writingExtension = () => (wysiwyg ? wysiwygExtension() : isLive() ? liveMode(liveOptions) : []);
  function paintWriting() {
    const isSource = !live && !wysiwyg;
    sourceButton.setAttribute('aria-pressed', String(isSource));
    sourceButton.title = isSource ? 'The note as its page (Cmd+Shift+I)' : 'The note as plain Rana text (Cmd+Shift+I)';
    if (!view) return;
    view.dispatch({ effects: writing.reconfigure(writingExtension()) });
    view.measure(); // its lines are of another height now: the numbers beside them go by it
  }

  /** The lock: unlocked, the note is edited in place, as its page; locked again, it is saved and read. */
  function toggleLock() {
    if (mode === 'edit') return exitEdit();
    enterEdit();
  }

  /** The source button and `:source`: the note as the Rana text it is written in, and back to its page. From the view, it is unlocked so. */
  function toggleSource() {
    if (note.media || note.content_type !== RANA) return setMessage('Only a note written in Rana is drawn as its page: this one is always its text.');
    if (mode !== 'edit') return enterEdit(false, true);
    if (wysiwyg) setWysiwyg(false);
    live = !live;
    paintWriting();
    view?.focus();
  }

  /** `:live`: from the view, into the editor in live mode; in the editor, in or out of it. */
  function toggleLive() {
    if (mode === 'edit') return toggleSource();
    if (note.media || note.content_type !== RANA) return setMessage('Live mode is for notes written in Rana.');
    enterEdit();
  }

  /** A link clicked in the editor, by its target: what a click on it in the page does. */
  async function followLink(target) {
    if (/^(?:https?:\/\/|mailto:)/i.test(target)) return void call('open_external', { url: target }).catch((err) => setMessage(String(err)));
    const missing = await call('open_note', { title: target }).then((n) => n.title.toLowerCase() !== target.toLowerCase(), (e) => /^(no note titled|several notes start)/.test(String(e)));
    if (!missing) return openNote(target);
    syncFromEditor();
    return promiseNote(target);
  }

  function setWysiwyg(on) {
    wysiwyg = on;
    if (!view) return;
    paintWriting();
    if (on) {
      // the writing is at the end, as at a prompt
      view.dispatch({ selection: { anchor: view.state.doc.length }, scrollIntoView: true });
      view.focus();
      if (vimMode !== 'insert') Vim.handleKey(getCM(view), 'i', 'user');
    }
    paintModeline();
  }

  /** `:wysiwyg-old`: into the older WYSIWYG mode from the view, and in the editor, in or out of it. */
  function toggleWysiwyg() {
    if (mode === 'edit' && wysiwyg) return setWysiwyg(false);
    if (note.media || note.content_type !== RANA) return setMessage('WYSIWYG mode is for notes written in Rana.');
    if (mode !== 'edit') enterEdit();
    if (mode === 'edit') setWysiwyg(true);
  }
  function setLanguage() {
    if (view) view.dispatch({ effects: language.reconfigure(languageFor(note.content_type)) });
  }
  function setEditable(on) {
    if (view) view.dispatch({ effects: editable.reconfigure(EditorView.editable.of(on)) });
  }

  async function insertClipboardImage(targetView, file = null) {
    if (!targetView || mode !== 'edit') return;
    const targetNoteId = note.id;
    const from = targetView.state.selection.main.from;
    const to = targetView.state.selection.main.to;
    try {
      let title = null;
      if (file) {
        const bytes = Array.from(new Uint8Array(await file.arrayBuffer()));
        title = await call('import_pasted_image', { mime: file.type || 'image/png', bytes });
      } else {
        title = await call('import_clipboard_image');
      }
      if (!title || note.id !== targetNoteId || view !== targetView || mode !== 'edit') return;
      const tag = `<image note="${title}"/>`;
      targetView.dispatch({
        changes: { from, to, insert: tag },
        selection: { anchor: from + tag.length },
      });
      setMessage(`Kept ${title} in vault (image note remains if edit is undone)`);
      void refreshSidebar();
    } catch (err) {
      setMessage(String(err));
    }
  }

  let stagingPastedImage = false;
  async function pasteImageAsNote(file = null) {
    if (capture || stagingPastedImage) return;
    if (mode === 'edit' && !stage.current) return;
    if (dialogEl.open || document.querySelector('dialog[open]')) return;
    stagingPastedImage = true;
    try {
      let prep = null;
      if (file) {
        const bytes = Array.from(new Uint8Array(await file.arrayBuffer()));
        prep = await call('prepare_pasted_image', { mime: file.type || 'image/png', bytes });
      } else {
        prep = await call('prepare_clipboard_image');
      }
      if (!prep || capture || (mode === 'edit' && !stage.current) || dialogEl.open || document.querySelector('dialog[open]')) return;
      openPasteImageModal(prep, {
        call,
        setMessage,
        onSaved: (title, createdNew, saved) => {
          if (createdNew) void refreshSidebar();
          enqueue(async () => {
            if (saved) {
              syncFromEditor();
              if (!(await save())) return;
              await showLoaded(saved);
            } else {
              await openNote(title);
            }
          });
        },
      });
    } catch (err) {
      setMessage(String(err));
    } finally {
      stagingPastedImage = false;
    }
  }

  function makeEditor() {
    const blockNonInsert = (e) => {
      // Undo and Redo from the menu are asked for by name, not typed: they are the editor's in any Vim mode
      if (mode === 'edit' && (e.inputType === 'historyUndo' || e.inputType === 'historyRedo')) return false;
      if (mode !== 'edit' || vimMode !== 'insert') {
        e.preventDefault();
        return true;
      }
      return false;
    };
    // a paste (Cmd-V, Edit ▸ Paste) is asked for by name too: it goes in at the cursor in any Vim mode
    const onPaste = (e, targetView) => {
      if (mode !== 'edit' || savingCapture) {
        e.preventDefault();
        return true;
      }
      const items = [...(e.clipboardData?.items || [])];
      const imgItem = items.find((it) => it.kind === 'file' && it.type.startsWith('image/'));
      const file = imgItem?.getAsFile() || [...(e.clipboardData?.files || [])].find((f) => f.type.startsWith('image/'));
      if (file) {
        e.preventDefault();
        void insertClipboardImage(targetView, file);
        return true;
      }
      const plain = e.clipboardData?.getData('text/plain') || '';
      if (!plain) {
        e.preventDefault();
        void insertClipboardImage(targetView, null);
        return true;
      }
      return false;
    };
    const state = EditorState.create({
      doc: note.content,
      extensions: [
        vim(),
        EditorState.transactionFilter.of((transaction) => savingCapture && transaction.docChanged ? [] : transaction),
        editable.of(EditorView.editable.of(mode === 'edit')),
        noteEditorExtensions({ contentType: note.content_type, call, setup: setup.of(basicSetup), language: language.of(languageFor(note.content_type)) }),
        writing.of(writingExtension()),
        // the source button's key; Quick Capture has no such button
        capture ? [] : Prec.highest(keymap.of([{ key: 'Mod-Shift-i', preventDefault: true, run: () => (enqueue(toggleSource), true) }])),
        // the model writes the next sentence; in Quick Capture the key saves
        capture ? [] : [writeOn.extension, Prec.highest(keymap.of([{ key: 'Mod-Shift-Enter', preventDefault: true, run: writeOnHere }]))],
        capture ? [] : dictation.extension,
        Prec.highest(
          EditorView.domEventHandlers({
            beforeinput: blockNonInsert,
            compositionstart: blockNonInsert,
            paste: onPaste,
            drop: blockNonInsert,
          }),
        ),
        EditorView.updateListener.of((u) => {
          if (u.docChanged || u.selectionSet) paintModeline();
          if (u.docChanged) scheduleAutosave();
          if (capture && u.docChanged) { note.content = u.state.doc.toString(); capture.changed(!isBlank()); }
        }),
      ],
    });
    view = new EditorView({ state, parent: editorHost });
    getCM(view).on('vim-mode-change', (e) => {
      vimMode = e.mode + (e.subMode ? (e.subMode === 'linewise' ? ' line' : ' block') : '');
      paintModeline();
    });
    // Alt, Alt toggles the symbols (lambda and λ) in the scripts of the note.
    editEl.addEventListener(
      'keydown',
      (e) => {
        if (!note.media && !editorHost.contains(e.target)) return;
        if (e.key === 'Alt') {
          if (!e.repeat && doubleAlt.press()) {
            e.preventDefault();
            e.stopPropagation();
            enqueue(prettify);
          }
        } else {
          doubleAlt.reset(); // some other key in between: not a double
        }
      },
      true,
    );
  }

  // the cursor of a note edited as its page is a record button; the plain text has none
  const dictation = createDictation({
    call,
    host: editorHost,
    allowed: () => mode === 'edit' && !note.media && note.content_type === RANA && (live || wysiwyg),
    setMessage: (text) => setMessage(text),
  });

  /** Cmd+Shift+Enter: one more sentence at the cursor, by the model. */
  function writeOnHere(target) {
    if (mode === 'edit') void writeOn.go(target, !/^(insert|replace)/.test(vimMode));
    return true;
  }

  /** Alt, Alt, the formatter: ask the backend to line up the tables and toggle the symbols in the scripts, and apply what comes back. */
  async function prettify() {
    syncFromEditor();
    const before = view.state.doc.toString();
    let after;
    try {
      after = await call('prettify', { content: before, contentType: note.content_type });
    } catch (e) {
      setMessage(String(e));
      return;
    }
    const changes = lineChanges(before, after);
    if (changes.length) view.dispatch({ changes });
  }

  function enterEdit(focusTitle = false, asSource = false) {
    if (isAppsOwn(note)) return setMessage(APPS_OWN_MESSAGE);
    if (note.lock === 'locked') return void viewEl.querySelector('.note-locked input')?.focus();
    if (turnHere()) return setMessage('This chat is being answered. Stop it to edit it.');
    if (mode === 'edit') return;
    mode = 'edit';
    live = !asSource;
    paintWriting();
    sourceButton.hidden = note.media || note.content_type !== RANA;
    noteHeader.closeMenu();
    setMessage('');
    const page = !viewEl.hidden && !capture && shownNote === note.id && !focusTitle;
    const at = viewEl.scrollTop;
    const wellHeight = page ? viewEl.querySelector('.note-meta')?.offsetHeight ?? 0 : 0;
    viewEl.hidden = true;
    editEl.hidden = false;
    titleInput.value = note.title;
    // an image kept in the vault has no text: its title, tags and fields are all there is to edit
    typeLabel.hidden = typeSelect.hidden = note.media;
    editorHost.hidden = note.media;
    typeSelect.disabled = Boolean(note.lock); // its type is locked with it
    if (!note.media) typeSelect.value = note.content_type;
    toolbar.hidden = note.media || !isMarkupType(note.content_type);
    tags.paint();
    paintMedia();
    paintFields();
    if (!view) makeEditor();
    else {
      setLanguage();
      setEditable(true);
    }
    doubleEsc.reset();
    if (focusTitle || note.media) {
      titleInput.focus();
    } else {
      view.focus();
      Vim.handleKey(getCM(view), 'i', 'user'); // straight into INSERT
    }
    fitWell(wellHeight);
    if (page) void coverEditor(at);
    paintModeline();
  }

  /** The well is as high as it is under the page: what does not fit in it under the toolbar scrolls. */
  function fitWell(height) {
    metaEl.style.height = '';
    if (!height) return;
    const room = height - (toolbar.hidden ? 0 : toolbar.offsetHeight);
    metaEl.style.height = `${Math.max(room, 4 * 24)}px`;
  }

  /** Scroll the editor to `at`, a screen at a time: it knows how high a line is only once it has been in view. */
  function scrollEditor(at) {
    const step = Math.max(editEl.clientHeight * 0.8, at / 60);
    for (let y = 0; at > 0 && y < at; y += step) {
      editEl.scrollTop = y;
      view.measure();
    }
    editEl.scrollTop = at;
  }

  /** The page stays in front of the editor until that is drawn as the page is, at the same place in the text: nothing is seen to move. */
  async function coverEditor(at) {
    viewEl.classList.add('in-front');
    viewEl.hidden = false;
    viewEl.scrollTop = at;
    try {
      if (isLive() && !wysiwyg) await Promise.race([drawWhole(view), new Promise((done) => setTimeout(done, 500))]);
    } finally {
      viewEl.classList.remove('in-front');
      if (mode === 'edit') {
        viewEl.hidden = true;
        scrollEditor(at);
      }
    }
  }

  /** The picture of an image note, drawn by the backend like any page, above the fields it is edited with. */
  async function paintMedia() {
    mediaEl.hidden = !note.media;
    if (!note.media) return void mediaEl.replaceChildren();
    try {
      mediaEl.innerHTML = await call('render', { content: '', contentType: note.content_type, noteId: note.id });
    } catch (e) {
      setMessage(String(e));
    }
  }

  // ---- the split (panes.js) -------------------------------------------------
  /** Side by Side: a second pane beside this one, and with one there, only the pane with the focus. */
  function toggleSplit() {
    if (capture) return;
    if (pane) return void pane.only();
    return enqueue(() => (panes.isOpen() ? panes.only() : panes.open('columns')));
  }
  function openSplit(dir, title) {
    if (capture) return;
    if (pane) return void pane.open(dir, title);
    return panes.open(dir, title);
  }
  /** Close this pane. The second only asks: the first saves it, and must not be waited for (see panes.js). */
  function closePane() {
    if (pane) return void pane.close();
    return panes.close(false);
  }
  function onlyPane() {
    if (!inSplit()) return setMessage('There is one pane.');
    if (pane) return void pane.only();
    return panes.only();
  }

  /** What is on show, for another pane to show: the place, how far it is read, and the cursor when it is being edited. */
  function leaving() {
    const editing = mode === 'edit';
    return { place: place(), top: (editing ? editEl : viewEl).scrollTop, editing, source: editing && !live, at: editing && view ? view.state.selection.main.head : 0 };
  }

  /** Show what another pane had on show (`leaving`). */
  async function take({ place: to, top, editing, source, at }) {
    if (to?.day) await openJournal(to.day);
    else {
      const n = to ? await call('get_note', { id: to.id }) : null;
      if (n) await showLoaded(n);
      else await showBlank();
    }
    viewEl.scrollTop = top;
    if (!editing) return;
    enterEdit(false, source);
    if (mode !== 'edit' || !view || note.media) return;
    view.dispatch({ selection: { anchor: Math.min(at, view.state.doc.length) } });
  }

  /** The keyboard to what is on show here. */
  function focusPane() {
    if (mode === 'edit' && !stage.current && !note.media) view?.focus();
  }

  /**
   * The other pane, or something it did, changed the vault: when the note on show here is not as the vault has it, it is
   * read again. What is written here and not saved is left alone: saving it puts the two together (`saveTogether`).
   */
  async function sync() {
    if (capture || turnHere() || isReplNote()) return;
    syncFromEditor();
    if (!everSaved) {
      // both panes on a day not written in yet: once the other has written in it, it is that note
      const day = prefab && isBlank() && mode === 'view' && !stage.current ? note.title.replaceAll('/', '-') : null;
      const made = day && (await call('journal', { date: day }).catch(() => null));
      if (made?.saved && !everSaved && isBlank()) await showLoaded(made.note);
      return;
    }
    const { id } = note;
    const clean = () => { syncFromEditor(); return note.id === id && everSaved && base && sameNote(note, base) && !view?.composing && !dialogEl.open; };
    if (!clean()) return;
    const fresh = await call('get_note', { id }).catch(() => undefined);
    if (fresh === undefined || !clean()) return;
    if (!fresh) {
      const name = note.title ? `“${note.title}”` : 'This note';
      await showBlank();
      return setMessage(`${name} was deleted.`);
    }
    if ((fresh.lock ?? null) !== note.lock) {
      putOnPage(fresh, { saved: true });
      return showInView({ sidebar: false });
    }
    if (sameNote({ ...fresh, fields: (fresh.fields ?? []).map(fieldShape) }, base)) {
      base.revision = fresh.revision;
      return;
    }
    applySaved(fresh);
    if (mode === 'edit') {
      if (!note.media) typeSelect.value = note.content_type;
      tags.paint();
      paintFields();
    } else {
      const top = viewEl.scrollTop;
      await paintView();
      viewEl.scrollTop = top;
    }
    paintModeline();
  }

  /** Before a note is locked again: what the other pane has written in it is saved while it still can be. */
  async function settleOther() {
    if (!pane) return !panes || panes.settle();
    // the first may be waiting for this one: it is waited for, but not for ever
    return Promise.race([pane.settle(), new Promise((done) => setTimeout(() => done(false), 3000))]);
  }

  async function exitEdit() {
    if (capture) { syncFromEditor(); await showInView({ sidebar: false }); return; }
    await dictation.finish();
    // a new note nothing was written in is not kept: Esc Esc backs out of it to the note that was on show before
    syncFromEditor();
    if (!everSaved && isBlank() && backTo) {
      const back = await call('get_note', { id: backTo }).catch(() => null);
      if (back) {
        setCalendarState(note.id, null);
        await showLoaded(back);
        return;
      }
    }
    if (!(await save())) return; // stay in the editor if it could not be saved
    setCalendarState(note.id, null);
    await showInView({ sidebar: false }); // saving has already refreshed the list
  }

  // ---- notes locked with a password ----------------------------------------
  const dialogEl = el('dialog');
  root.append(dialogEl);
  const locks = createNoteLocks({
    note,
    getEverSaved: () => everSaved,
    getBase: () => base,
    dialogEl,
    bodyEl,
    call,
    enqueue,
    save,
    syncFromEditor,
    putOnPage,
    showInView,
    cancelPaint: () => {
      paintTicket++;
    },
    refreshSidebar,
    setMessage,
    // a note that is not an unlocked one is not in the way of locking
    settleOther: async () => (pane ?? panes?.page())?.lock() !== 'open' || settleOther(),
    changed: () => (pane ? pane.changed() : void panes?.page()?.sync()),
    pane, // the first pane alone counts the time nothing is done, for both
  });
  const { draw, openLocked, lockNow, lockNote, changeNotePassword, removeLock } = locks;

  // ---- commands: :w, :saveas, :lock ---------------------------------------

  function openSaveAs() {
    if (pane) return void pane.saveAs();
    if (!scratch) {
      setMessage('This vault is already saved.');
      return;
    }
    let chosen = null;
    const pathText = el('span', '(no file chosen)');
    const choose = el('button', 'Choose file…', { type: 'button' });
    choose.addEventListener('click', async () => {
      const p = await saveDialog({ defaultPath: 'notes.vault.db' });
      if (p) {
        chosen = p;
        pathText.textContent = p;
      }
    });
    const pass = el('input', '', { type: 'password', autocomplete: 'off' });
    const confirm = el('input', '', { type: 'password', autocomplete: 'off' });
    const err = el('p', '', { role: 'alert' });
    const form = el('form', '', { method: 'dialog' });
    const passLabel = el('label', 'Passphrase: ');
    passLabel.append(pass);
    const confirmLabel = el('label', 'Confirm: ');
    confirmLabel.append(confirm);
    form.append(
      el('h2', 'Save as vault'),
      el('div'),
      choose,
      ' ',
      pathText,
      el('p'),
      passLabel,
      el('br'),
      confirmLabel,
      el('p', 'If you lose this passphrase the vault cannot be recovered.'),
      err,
      el('button', 'Save', { type: 'submit' }),
      ' ',
    );
    const cancel = el('button', 'Cancel', { type: 'button' });
    cancel.addEventListener('click', () => dialogEl.close());
    form.append(cancel);
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      if (!chosen) return void (err.textContent = 'Choose where to save the vault.');
      if (!pass.value) return void (err.textContent = 'Enter a passphrase.');
      if (pass.value !== confirm.value) return void (err.textContent = 'The passphrases do not match.');
      if (!(await save())) return void (err.textContent = message.textContent);
      if (!(await settleOther())) return void (err.textContent = 'The note in the other pane could not be saved.');
      try {
        await call('save_scratch', { path: chosen, passphrase: pass.value });
        scratch = false;
        vaultPath = chosen;
        panes?.page()?.vaultIs(chosen);
        dialogEl.close();
        paintModeline();
      } catch (ex) {
        err.textContent = String(ex);
      }
    });
    dialogEl.replaceChildren(form);
    dialogEl.showModal();
  }

  /**
   * `:lock`, and logging out (the window's close, Quit, `:q`): the note on show is saved and the vault closed, to the login
   * screen. A scratch vault is only in memory: it asks first, unless `discard` says it may go (it has no notes of its own).
   * Says whether the vault was closed.
   */
  async function lockVault({ discard = false } = {}) {
    if (pane) return void pane.lockVault();
    if (scratch) {
      if (!discard && !(await confirmDialog('Discard this scratch vault?', 'This scratch vault exists only in memory and will be lost. Use :saveas first to keep it.', 'Discard'))) return false;
    } else {
      if (panes && !(await panes.settle())) return false;
      if (!(await save())) return false;
      await locks.drawn();
    }
    panes?.drop(true);
    const closed = await invoke('lock');
    onLock(closed?.warning ?? '');
    return true;
  }

  const confirmDialog = (heading, text, label) => askConfirm(dialogEl, heading, text, label);
  const conflictDialog = (names, mayCopy = true) => askConflict(dialogEl, names, mayCopy);

  /** Show a blank note, in view mode, with nothing saved behind it. */
  async function showBlank() {
    stage.close();
    putOnPage(blankNote(), { saved: false });
    await showInView();
  }

  /** File ▸ Delete Note: after asking, delete the note on show, and show a blank one. */
  async function deleteNote() {
    if (dialogEl.open) return;
    syncFromEditor();
    if (!everSaved) {
      if (isBlank()) return setMessage('There is nothing to delete.');
      if (!(await confirmDialog('Discard this note?', 'It has not been saved, so it will be lost.', 'Discard'))) return;
      return showBlank();
    }
    const name = note.title ? `“${note.title}”` : 'this note';
    // a REPL session takes the chats it owns with it (docs/How to use the REPL.rana): say which
    const owned = repl.isReplNote() ? await call('repl_owned_chats', { id: note.id }).catch(() => []) : [];
    const also = owned.length ? ` So will the ${owned.length === 1 ? 'chat' : `${owned.length} chats`} it owns: ${owned.map((t) => `“${t}”`).join(', ')}.` : '';
    if (!(await confirmDialog(`Delete ${name}?`, `It, its tags and its fields will be gone, and this cannot be undone.${also}`, 'Delete note'))) return;
    try {
      await call('delete_note', { noteId: note.id });
    } catch (e) {
      return setMessage(String(e));
    }
    const gone = note.id;
    await showBlank();
    visited.forget(gone);
  }

  /** The type chip of the footer: the note's text is written in the markup of `type`, and it is saved as one. No asking:
   *  what a format cannot say is lost the same way every time (see `rana::convert`). */
  async function convertTo(type) {
    if (dialogEl.open) return;
    syncFromEditor();
    const from = note.content_type;
    let out;
    try {
      out = await call('convert_text', { content: note.content, from, to: type, title: note.title });
    } catch (e) {
      return setMessage(String(e));
    }
    note.content = out;
    note.content_type = type;
    typeSelect.value = type;
    setEditorText(out, { fresh: true });
    setLanguage();
    toolbar.hidden = !isMarkupType(type);
    if (!(await save())) return;
    await paintView();
    paintModeline();
    void refreshSidebar();
  }

  /** `:backups`: every vault's backups, to restore one as a new vault. */
  function openBackups() {
    if (dialogEl.open) return;
    return showBackups(dialogEl, (path) => setMessage(`Restored as ${path}. It is on the list of vaults (:lock).`));
  }

  /** `:export`, File ▸ Export as HTML: what is being written is saved first, so that it is in the file. */
  async function exportHtml() {
    if (dialogEl.open) return;
    if (mode === 'edit' && !(await save())) return;
    if (!(await settleOther())) return setMessage('The note in the other pane could not be saved.');
    await locks.drawn();
    const name = scratch ? 'Notes' : vaultPath.split(/[\\/]/).pop().split('.')[0] || 'Notes';
    try {
      await showExport(dialogEl, call, name, setMessage);
    } catch (e) {
      setMessage(String(e));
    }
  }

  /** File ▸ Import File / Import Folder: the note being written is saved first; one note imported is opened. */
  async function importFromMenu(folder) {
    if (dialogEl.open) return;
    let paths;
    try {
      paths = await choosePaths(openDialog, folder);
    } catch (e) {
      return setMessage(String(e));
    }
    if (paths.length) await startImport(paths);
  }

  // ---- recordings dropped on the text being written ----
  const hearing = new Set(); // the files being transcribed for this page, whose progress it shows
  const fileName = (path) => path.split(/[\\/]/).pop();

  /** Where in the text a drop at `position` lands, or null when it is not on a Rana text being written. */
  function droppedAt(position) {
    if (mode !== 'edit' || !view || stage.current || !position || note.media || note.content_type !== RANA) return null;
    const [x, y] = [position.x / devicePixelRatio, position.y / devicePixelRatio];
    const box = editorHost.getBoundingClientRect();
    if (x < box.left || x > box.right || y < box.top || y > box.bottom) return null;
    return view.posAtCoords({ x, y }, false);
  }

  /** Files dropped on the page. A recording dropped on the text goes in there; everything else is imported. */
  async function dropFiles(paths, position) {
    const at = droppedAt(position);
    const routed = at == null ? [] : await call('drop_plan', { paths });
    const recordings = routed.filter((r) => r.route === 'recording');
    if (!recordings.length) return startImport(paths);
    // the players at once, on lines of their own after the line dropped on; what is said under each when it is known
    const doc = view.state.doc;
    const from = doc.lineAt(Math.min(at, doc.length)).to;
    const [before, after] = [doc.sliceString(0, from), doc.sliceString(from, from + 2)];
    const lead = !before || before.endsWith('\n\n') ? '' : before.endsWith('\n') ? '\n' : '\n\n';
    const trail = after === '\n\n' ? '' : '\n';
    view.dispatch({ changes: { from, insert: lead + recordings.map((r) => r.tag).join('\n\n') + trail } });
    const into = { id: note.id, locked: Boolean(note.lock) };
    const rest = routed.filter((r) => r.route !== 'recording').map((r) => r.path);
    // not in the queue: it takes a while, and the writing goes on. The other files open a note, so they are after
    void (async () => {
      for (const r of recordings) await transcribeInto(into, r);
      if (rest.length) await enqueue(() => startImport(rest));
    })();
  }

  /** Put what is said in a recording under its player in the note `id`, or in a note of its own if that is no longer on show. */
  async function transcribeInto({ id, locked }, { path, tag }) {
    const name = fileName(path);
    setMessage(`Transcribing ${name}…`);
    hearing.add(path);
    let text;
    try {
      text = await call('transcribe_recording', { path });
    } catch (e) {
      return setMessage(`${name}: ${e}`);
    } finally {
      hearing.delete(path);
    }
    await enqueue(async () => {
      if (!teardown) return; // the vault was closed
      syncFromEditor();
      const reading = mode !== 'edit';
      if (note.id === id && note.content.includes(tag) && !(reading && stage.current)) {
        if (reading) enterEdit();
        if (mode === 'edit' && view) {
          const end = view.state.doc.toString().indexOf(tag) + tag.length;
          view.dispatch({ changes: { from: end, insert: `\n\n${text}` } });
          if (reading) await exitEdit();
          return setMessage(`Transcribed ${name}.`);
        }
      }
      // what was for a locked note is not written where anyone can read it
      if (locked) return setMessage(`${name} was not transcribed into the locked note, which was left. Drop it there again.`);
      const kept = await call('import_recording', { path, text });
      await refreshSidebar();
      setMessage(kept.created ? `The note ${name} was dropped on was left: its transcript is the note “${kept.title}”.` : `${name} is already in the vault, as “${kept.title}”.`);
    });
  }

  /** What the note holds is saved first. The import itself is not waited for: a model may take minutes over a file. */
  async function startImport(paths) {
    syncFromEditor();
    if (await save()) void bringIn(paths);
  }

  /** A dragged link: one with a DOI becomes a reference. Text dragged about the page is neither, and nothing is said. */
  async function startDoi() {
    const { doi, link } = await call('dragged_doi');
    if (!doi) return link ? setMessage('That link has no DOI in it.') : undefined;
    syncFromEditor();
    if (await save()) void bringDoi(doi);
  }

  async function bringDoi(doi) {
    setMessage(`Looking up ${doi}…`);
    let cite;
    try {
      cite = await call('reference_from_doi', { doi });
    } catch (e) {
      return setMessage(String(e));
    }
    await enqueue(async () => {
      await refreshSidebar();
      syncFromEditor();
      if (!(await save())) return;
      await showLoaded(await call('open_note', { title: cite.title }));
      setMessage(cite.created ? `Added the reference ${cite.title}.` : `Already in the Library: ${cite.title}.`);
    });
  }

  async function bringIn(paths) {
    setMessage(paths.length === 1 ? `Importing ${fileName(paths[0])}…` : `Importing ${paths.length} files…`);
    let done;
    paths.forEach((p) => hearing.add(p));
    try {
      done = await importPaths({ dialogEl, call, paths });
    } catch (e) {
      return setMessage(String(e));
    } finally {
      paths.forEach((p) => hearing.delete(p));
    }
    if (!done) return setMessage('Import stopped.');
    // in its turn again: show what came in. With nothing to show, the note on show stays
    await enqueue(async () => {
      await refreshSidebar();
      const { openId, openTitle } = done;
      if (openId || openTitle) {
        syncFromEditor();
        if (!(await save())) return;
        await showLoaded(await call(openId ? 'get_note' : 'open_note', openId ? { id: openId } : { title: openTitle }));
      }
      setMessage(done.summary);
    });
  }

  /** File ▸ Delete Vault: after asking, delete the open vault and return to the start. */
  async function deleteVault() {
    if (pane) return void pane.deleteVault();
    if (dialogEl.open) return;
    const text = scratch
      ? 'This scratch vault exists only in memory. Everything in it will be lost.'
      : `This deletes the file ${vaultPath} and every note in it. It cannot be undone. Backups already made are kept (:backups).`;
    if (!(await confirmDialog('Delete this vault?', text, 'Delete vault'))) return;
    panes?.drop(true);
    try {
      await invoke('delete_vault');
    } catch (e) {
      // the vault is closed before its file is removed, so it may be gone even though this failed
      const closed = await invoke('status').then((st) => st.mode === 'none', () => false);
      if (!closed) return setMessage(String(e));
      return onLock(String(e));
    }
    onLock();
  }

  /** `:open title`: save this note, then show the one with that title. */
  async function openNote(title) {
    syncFromEditor();
    if (!(await save())) return;
    let n;
    try {
      n = await call('open_note', { title });
    } catch (e) {
      setMessage(String(e));
      return;
    }
    await showLoaded(n);
  }

  /** `:edit title`: the note of exactly that title, in the editor; with none, a new one of that title. (Not `editNote`,
   *  which is Edit ▸ Edit Note: two functions of one name in one scope, and the second is the only one.) */
  async function editTitled(title) {
    if (!title) return setMessage('Usage: :edit title');
    syncFromEditor();
    if (!(await save())) return;
    let n = null;
    try {
      n = await call('open_note', { title });
    } catch (e) {
      if (!/^(no note titled|several notes start)/.test(String(e))) return setMessage(String(e));
    }
    // `open_note` also takes the start of a title: here that is a title of its own
    if (n?.title !== title) return promiseNote(title);
    await showLoaded(n);
    enterEdit();
  }

  /** A new chat, after the setup of a model when new chats have none. "Not now" is for as long as the window is open. */
  let setupSkipped = false;
  async function newChat() {
    if (!setupSkipped && !dialogEl.open && (await call('setup_needed').catch(() => false))) {
      return setupModel({
        then: () => openChat(),
        skip: () => {
          setupSkipped = true;
          enqueue(openChat);
        },
      });
    }
    await openChat();
  }

  /** The setup sets new chats, and `chat`, when it was opened from one. */
  async function setupModel({ then, skip, chat } = {}) {
    if (dialogEl.open) return;
    syncFromEditor();
    if (!(await save())) return;
    await openModelSetup(dialogEl, {
      call,
      pick: openDialog,
      skip,
      done: (model) =>
        enqueue(async () => {
          if (chat) await call('set_bound', { noteId: chat, prop: 'fields.model', control: { type: 'text', checked: false, value: model.title } });
          // the note on the page may be one of those it wrote
          const fresh = await call('get_note', { id: note.id });
          if (fresh && JSON.stringify(fresh.fields) !== JSON.stringify(note.fields)) {
            applySaved(fresh);
            await paintView();
          }
          await refreshSidebar();
          if (then) await then();
          setMessage(chat ? `This chat and new ones use "${model.title}"` : `New chats use "${model.title}"`);
        }),
    });
  }

  async function openChat() {
    syncFromEditor();
    if (!(await save())) return;
    let created;
    try {
      created = await call('open_chat');
    } catch (e) {
      return setMessage(String(e));
    }
    await showLoaded(created);
    void refreshSidebar();
    footerEl.querySelector('.llm-composer textarea')?.focus();
  }

  async function openCalendar(title) {
    syncFromEditor();
    if (!(await save())) return;
    let opened;
    try {
      opened = await call('open_calendar', { title: title || null });
    } catch (e) {
      return setMessage(String(e));
    }
    await showLoaded(opened);
    void refreshSidebar();
  }

  /** `:news`: the note the headlines are under, made the first time. */
  async function openNews() {
    syncFromEditor();
    if (!(await save())) return;
    await showLoaded(await call('open_news'));
  }

  /** `:journal` is today's journal, `:journal 2026-11-13` that day's: save this note, then show the day. */
  async function openJournal(date) {
    syncFromEditor();
    if (!(await save())) return;
    let opened;
    try {
      opened = await call('journal', { date: date || null });
    } catch (e) {
      setMessage(String(e));
      return;
    }
    if (opened.saved) return showLoaded(opened.note);
    // a day with no note yet: shown, and kept only once something is written in it
    stage.close();
    const n = opened.note;
    putOnPage({ ...n, media: false }, { saved: false, prefab: { title: n.title, content: n.content, tags: [...n.tags], fields: n.fields ?? [] } });
    await showInView();
  }

  // ---- the landing: today's journal, and the next day's when the day turns -----------------------------------------
  /** A day as the journal writes it (`2026-12-11`), by the local clock, as the backend reads it. */
  const dayOf = (d = new Date()) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
  let landed = null; // { id, day }: the journal day the window opened (or turned) on, while it may still turn

  /** Open on today's journal (Settings ▸ Vault ▸ Opening): the day's note when it has one, so the day goes on where it
   *  was left; otherwise its prefab, which is saved only once something is written in it. */
  async function land() {
    landed = null;
    if (landing() !== 'journal') return;
    const day = dayOf();
    await openJournal(day);
    if (note.tags.includes('Journal')) landed = { id: note.id, day };
  }

  /** Checked each minute and when the window is shown again: the day has turned, and the window is still on the day it
   *  landed on, being read and not written in (nothing typed in its log either): it turns to the new day. The day left
   *  behind is kept if something was written in it; if nothing was, it was never saved, so nothing is left of it. */
  function dayTurned() {
    if (!landed || dayOf() === landed.day) return;
    if (note.id !== landed.id) {
      landed = null; // the window was taken elsewhere: it is not the landing any more
      return;
    }
    const busy = mode !== 'view' || stage.current || dialogEl.open || !cmdForm.hidden || logInputText(viewEl).trim();
    if (!busy) void enqueue(async () => { if (note.id === landed?.id) await land(); });
  }

  /** Open a note from the sidebar, by id. */
  async function openById(id) {
    syncFromEditor();
    if (!(await save())) return;
    let n;
    try {
      n = await call('get_note', { id });
    } catch (e) {
      setMessage(String(e));
      return;
    }
    if (!n) {
      setMessage('That note is gone.');
      await refreshSidebar();
      return;
    }
    await showLoaded(n);
  }

  /** Back and Forward (`dir`): save this note, then show the one it names, where it was read to. One that is gone is
   *  passed over. */
  async function travel(dir) {
    syncFromEditor();
    if (!(await save())) return;
    for (let to = visited.next(dir, place()); to; to = visited.next(dir, place())) {
      const n = to.day ? null : await call('get_note', { id: to.id });
      if (!to.day && !n) {
        visited.forget(to.id);
        continue;
      }
      travelling = { dir, place: to };
      try {
        await (to.day ? openJournal(to.day) : showLoaded(n));
      } finally {
        travelling = null;
      }
      viewEl.scrollTop = to.top;
      return;
    }
  }

  /** Make a note loaded from the vault the one on show, in view mode. */
  async function showLoaded(n) {
    if (note.id && note.id !== n.id && note.title && !isReplNote()) repl.setLastTitle(note.title);
    stage.close();
    putOnPage(n, { saved: true });
    await showInView();
  }

  /** Start the note a missing link promises: a blank draft with that title, in the editor. */
  async function promiseNote(title) {
    stage.close();
    if (!(await save())) return;
    putOnPage(blankNote(title), { saved: false, promised: title });
    mode = 'view';
    enterEdit();
  }

  /**
   * New Tagged Note: a blank note tagged with this one. While the Notes tab shows titles as a tree, it is also under this
   * one in it: its title starts as this one's path (`A/B/C/`), the cursor after it.
   */
  async function newTagged() {
    const parent = note.title.trim();
    const delimiter = loadSidebarState(ui).notesDelimiter || '';
    await newNote([parent], delimiter && { title: titleUnder(parent, delimiter, titleSpacing()), delimiter });
  }

  /** File ▸ New Note: save this note, then start a blank one in the editor. `under` is the path its title starts with. */
  async function newNote(withTags = [], under = null) {
    stage.close();
    if (!(await save())) return;
    editEl.inert = false; // see startNote
    putOnPage({ ...blankNote(under?.title), tags: [...withTags] }, { saved: false });
    if (withTags.length) begun = { note: snapshot(), delimiter: under?.delimiter ?? '' };
    mode = 'view';
    viewEl.hidden = true;
    enterEdit(Boolean(under));
    if (under) {
      titleInput.setSelectionRange(titleInput.value.length, titleInput.value.length);
      Vim.handleKey(getCM(view), 'i', 'user'); // the text is ready to be written in after the title
    }
    await refreshSidebar();
  }

  // Right-click on the note as it is read. It offers what the File menu and the toolbar do, by the same functions
  // (newNote, extract, copyNote, deleteNote), so there is one of each. The editor has no menu of its own yet: it will be another.
  let releaseHeld = () => {};
  if (!capture) {
    const showContextMenu = (x, y) => {
      if (mode !== 'view' || dialogEl.open) return;
      const read = readSelectionRange(); // what is selected in the page, found in the text: Extract replaces it in place
      const sel = window.getSelection();
      const picked = sel && !sel.isCollapsed && sel.rangeCount && bodyEl.contains(sel.getRangeAt(0).commonAncestorContainer) ? sel.toString().trim() : '';
      openContextMenu(x, y, [
        { label: 'Back', icon: 'arrow-left', disabled: !visited.next('back', place()), act: () => enqueue(() => travel('back')) },
        { label: 'Forward', icon: 'arrow-right', disabled: !visited.next('forward', place()), act: () => enqueue(() => travel('forward')) },
        '-',
        { label: 'New Note', icon: 'note-pencil', act: () => startNote() },
        // tagged with this note, as Extract's note is (TiddlyWiki's "new here"): this note lists it among its tagged
        { label: 'New Tagged Note', icon: 'tag', disabled: !note.title.trim(), act: () => enqueue(newTagged) },
        ...(picked ? [{ label: 'Extract', icon: 'hand-withdraw', disabled: note.lock, act: () => enqueue(() => (read ? extract('transclude', read) : extract('transclude', null, picked))) }] : []),
        '-',
        { label: 'Copy', icon: 'copy', title: picked ? 'Copy what is selected' : 'Copy the note’s text', act: () => enqueue(() => copyText(picked)) },
        { label: 'Copy To', icon: 'clipboard-text', items: [
          ...FORMATS.map(([to, label, ic]) => ({ label, icon: ic, disabled: !hasText(), act: () => enqueue(() => copyAs(to, label)) })),
          { label: 'PNG', icon: 'image', act: () => enqueue(() => copyAs('png', 'PNG')) },
        ] },
        { label: 'Export To', icon: 'export', items: [
          ...FORMATS.map(([to, label, ic]) => ({ label: `${label}…`, icon: ic, disabled: !hasText() || !!note.lock, act: () => enqueue(() => exportAs(to, label)) })),
          { label: 'PNG…', icon: 'image', disabled: !!note.lock, act: () => enqueue(() => exportAs('png', 'PNG')) },
        ] },
        '-',
        { label: 'Delete', icon: 'trash', danger: true, act: () => enqueue(deleteNote) },
      ]);
    };
    // The menu opens when the button is let go, not when it goes down. Some systems say `contextmenu` on the press
    // (macOS) and some on the release (Windows): so the press is noted, and the menu waits for the release if it is
    // still held when the page is told.
    let held = false;
    viewEl.addEventListener('mousedown', (e) => {
      held = e.button === 2 || (e.button === 0 && e.ctrlKey);
      if (held && !e.target.closest?.('a, input, textarea, select, dialog')) e.preventDefault(); // the press leaves the selection as it is
    });
    const letGo = () => { held = false; };
    document.addEventListener('mouseup', letGo, true);
    releaseHeld = () => document.removeEventListener('mouseup', letGo, true);
    viewEl.addEventListener('contextmenu', (e) => {
      if (mode !== 'view' || dialogEl.open || e.target.closest?.('a, input, textarea, select, dialog')) return;
      e.preventDefault();
      const { clientX: x, clientY: y } = e;
      if (!held) return showContextMenu(x, y);
      document.addEventListener('mouseup', () => showContextMenu(x, y), { once: true });
    });
  }

  // `:mcp` shows whether the MCP server is on, with the address and token a client needs; `:mcp on` and `:mcp off` switch it,
  // `:mcp rw` and `:mcp ro` let clients write or not. Only notes whose `coqui:permissions` lists `mcp` are shared.
  async function mcpCommand(arg) {
    if (arg && !['on', 'off', 'rw', 'ro'].includes(arg)) {
      setMessage('Usage: :mcp [on|off|rw|ro]');
      return;
    }
    let s;
    if (arg === 'on') s = await invoke('mcp_enable');
    else if (arg === 'off') s = await invoke('mcp_disable');
    else if (arg === 'rw') s = await invoke('mcp_set_write', { allow: true });
    else if (arg === 'ro') s = await invoke('mcp_set_write', { allow: false });
    else s = await invoke('mcp_status');
    const modeLabel = s.writable ? 'read-write' : 'read-only';
    setMessage(s.enabled ? `MCP on (${modeLabel}): ${s.url} token ${s.token}` : 'MCP off (:mcp on for read-only, :mcp rw for read-write)');
  }

  const plural = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`;
  /**
   * After the vault changed under the page: show the note on screen again, as the vault has it now (only when it is not
   * being edited). It is read back, not saved first: what the page holds is the note as it was, and saving that would put
   * it back. Says whether it did.
   */
  async function reloadIfTouched(notes) {
    if (mode !== 'view' || stage.current || !notes.some((n) => n.id === note.id)) return false;
    const fresh = await call('get_note', { id: note.id });
    if (!fresh) {
      // deleted from outside the page (an MCP client): not left on show as if it were there
      const name = note.title ? `“${note.title}”` : 'This note';
      await showBlank();
      setMessage(`${name} was deleted.`);
      return true;
    }
    await showLoaded(fresh);
    return true;
  }

  /** `:restore-initial-notes`: the notes that ship with the app are put back as shipped, whether deleted or edited. */
  async function restoreInitialNotes() {
    try {
      const r = await invoke('restore_initial_notes');
      for (const [id, title] of r.restored) {
        const fresh = await call('get_note', { id });
        if (!fresh) continue;
        appliedSetting(fresh);
        await reloadIfTouched([{ id }]);
      }
      await refreshSidebar();
      const skipped = r.skipped.length ? ` Left alone, since another note has the title: ${r.skipped.join(', ')}.` : '';
      setMessage(`Restored ${plural(r.restored.length, 'initial note')}: ${r.restored.map(([, t]) => t).join(', ')}.${skipped}`);
    } catch (e) {
      setMessage(String(e));
    }
  }

  /** `:restore name`: one note that ships with the app is put back as shipped (see `:restore-initial-notes` for all of them). */
  async function restoreInitialNote(name) {
    try {
      const r = await invoke('restore_initial_note', { name });
      for (const [id] of r.restored) {
        const fresh = await call('get_note', { id });
        if (!fresh) continue;
        appliedSetting(fresh);
        await reloadIfTouched([{ id }]);
      }
      await refreshSidebar();
      if (r.skipped.length) return setMessage(`Left alone, since another note has the title: ${r.skipped.join(', ')}.`);
      setMessage(`Restored ${r.restored.map(([, t]) => t).join(', ')}.`);
    } catch (e) {
      setMessage(String(e));
    }
  }

  /**
   * The editor commands: the one list, read both by the `:` box in view mode and by Vim's `:` in the editor. `name` is
   * the full name, `short` the shortest prefix Vim takes for it (and a name the `:` box knows too), `also` other names of it.
   * Each command takes the words typed after it, and all of that as it was typed.
   */
  const COMMANDS = [
    { name: 'write', short: 'w', run: (args, rest) => (rest ? saveTitled(rest) : save()) },
    { name: 'close', short: 'c', run: () => (inSplit() ? closePane() : closeNote()) },
    { name: 'split', short: 'sp', run: (args, rest) => openSplit('rows', unquoted(rest)) },
    { name: 'vsplit', short: 'vs', also: ['vsp'], run: (args, rest) => openSplit('columns', unquoted(rest)) },
    { name: 'only', short: 'on', run: () => onlyPane() },
    { name: 'saveas', short: 'sav', run: () => openSaveAs() },
    { name: 'lock', short: 'lock', run: () => lockVault() },
    { name: 'quit', short: 'q', run: () => (inSplit() ? closePane() : invoke('session_request_quit')) },
    { name: 'lock-note', short: 'lock-note', run: () => lockNote() },
    { name: 'lock-now', short: 'lock-now', run: () => lockNow() },
    { name: 'note-password', short: 'note-password', run: () => changeNotePassword() },
    { name: 'remove-lock', short: 'remove-lock', run: () => removeLock() },
    { name: 'keyring', short: 'keyring', run: (args) => newKeyring(args.join(' ')) },
    { name: 'backups', short: 'backups', run: () => openBackups() },
    { name: 'performance', short: 'performance', run: () => sidebar.settings('performance') },
    { name: 'export', short: 'export', run: () => exportHtml() },
    { name: 'restore-initial-notes', short: 'restore-initial-notes', run: () => restoreInitialNotes() },
    { name: 'restore', short: 'restore', run: (args) => restoreInitialNote(args.join(' ')) },
    { name: 'open', short: 'o', run: (args) => openNote(args.join(' ')) },
    { name: 'edit', short: 'e', run: (args) => editTitled(args.join(' ')) },
    { name: 'journal', short: 'journal', run: (args) => openJournal(args[0] || '') },
    { name: 'news', short: 'news', run: () => openNews() },
    { name: 'calendar', short: 'cal', run: (args) => openCalendar(args.join(' ')) },
    { name: 'chat', short: 'chat', run: () => newChat() },
    { name: 'model-setup', short: 'model-setup', run: () => setupModel() },
    { name: 'repl', short: 'repl', run: () => openRepl() },
    { name: 'wysiwyg', short: 'wy', run: () => toggleLock() },
    { name: 'wysiwyg-old', short: 'wysiwyg-old', run: () => toggleWysiwyg() },
    { name: 'source', short: 'source', run: () => toggleSource() },
    { name: 'live', short: 'live', run: () => toggleLive() },
    { name: 'mcp', short: 'mcp', run: (args) => mcpCommand(args[0] || '') },
  ];

  /** A title as it is typed after a command: with quotes around it, or without. */
  const unquoted = (text) => (/^"[\s\S]*"$/.test(text) && text.length > 1 ? text.slice(1, -1) : text).trim();

  /** `:w "Title"`: save the note under that title. One that has another is renamed, as by its title box, and links to it follow. */
  async function saveTitled(text) {
    const title = unquoted(text);
    if (!title || /^"/.test(title)) return setMessage('Usage: :w "Title"');
    if (isAppsOwn(note)) return setMessage(APPS_OWN_MESSAGE);
    if (note.lock === 'locked') return setMessage('This note is locked: unlock it to rename it.');
    if (turnHere()) return setMessage('This chat is being answered. Stop it to rename it.');
    if (mode === 'view' && isReplNote()) return setMessage('A REPL cannot be renamed while it is on show.');
    const was = note.title;
    note.title = titleInput.value = title;
    const saved = await save();
    if (!saved) note.title = titleInput.value = was; // the title is taken, say: the reason is shown
    paintHeaderTitle();
    paintModeline();
    if (!saved) return;
    void paintMeta();
    if (!message.textContent) setMessage(`Saved as “${note.title}”.`);
  }

  /** A command line, as typed after `:`: the first word is the command, the rest are its arguments. */
  async function runCommand(text) {
    const [, name, rest] = /^([^\s"]*)\s*([\s\S]*)$/.exec(text.trim()); // `:w"Title"` needs no space
    if (!name) return;
    const command = COMMANDS.find((c) => c.name === name || c.short === name || c.also?.includes(name));
    if (!command) return setMessage(`Not an editor command: ${name}`);
    await command.run(rest ? rest.split(/\s+/) : [], rest);
  }

  for (const { name, short } of COMMANDS) {
    Vim.defineEx(name, short, (cm, params) => enqueue(() => runCommand(`${name} ${params?.argString || ''}`)));
  }

  // `:` in view mode opens a small command line with the same commands.
  function openCmd() {
    cmdForm.hidden = false;
    cmdInput.value = '';
    cmdInput.focus();
  }
  function closeCmd() {
    cmdForm.hidden = true;
    if (document.activeElement) document.activeElement.blur();
  }
  cmdForm.addEventListener('submit', (e) => {
    e.preventDefault();
    const text = cmdInput.value;
    closeCmd();
    enqueue(() => runCommand(text));
  });
  cmdInput.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') closeCmd();
  });

  // ---- keys in view mode --------------------------------------------------
  const handleVimScroll = createVimScroll();

  // Ctrl-W, then a key, as in Vim: the panes. Not while typing (Ctrl-W takes the last word back there).
  let windowKeyAt = 0;
  const onWindowKey = (e) => {
    if (capture || e.isComposing) return false;
    const taken = () => { e.preventDefault(); e.stopPropagation(); return true; };
    if (windowKeyAt && Date.now() - windowKeyAt < 3000) {
      if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return false;
      windowKeyAt = 0;
      const k = e.key.toLowerCase();
      if (!e.metaKey && !e.altKey && (pane ? pane.windowKey(k) : panes.windowKey(k))) return taken();
      return false;
    }
    if (!e.ctrlKey || e.metaKey || e.altKey || e.key.toLowerCase() !== 'w' || dialogEl.open) return false;
    const typing = e.target.closest?.('input, textarea, select, [contenteditable="true"]');
    if (typing && !(view && view.contentDOM === typing && !/^(insert|replace)/.test(vimMode))) return false;
    windowKeyAt = Date.now();
    return taken();
  };
  /** The keyboard is still in this page after a press on the sidebar, but the second pane has the focus: the key is its. */
  const forSecond = (e) => (panes?.onSecond() && e.target === document.body && !dialogEl.open ? panes.page() : null);

  const onKey = (e) => {
    if (forSecond(e)) return forSecond(e).key(e);
    if (stage.current) {
      // Esc gives the stage up (an open Annotate form takes its own Esc first)
      if (e.key === 'Escape' && !dialogEl.open) {
        e.preventDefault();
        stage.close();
        return;
      }
      if (e.target.closest && e.target.closest('input, textarea, select, dialog, .cm-editor')) return;
      handleVimScroll(e, stageEl);
      return;
    }
    if (capture || mode !== 'view') return;
    if (e.target.closest && e.target.closest('input, textarea, select, dialog, .cm-editor')) return;
    if (handleVimScroll(e, viewEl)) return;
    if ((e.metaKey || e.ctrlKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === 'i') {
      e.preventDefault();
      if (!note.lock || note.lock === 'open') enqueue(toggleSource);
      return;
    }
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === 'i') {
      e.preventDefault();
      enterEdit();
    } else if (e.key === 'A') {
      e.preventDefault();
      enqueue(toggleLock);
    } else if (e.key === ':') {
      e.preventDefault();
      openCmd();
    }
  };
  const onScroll = () => {
    if (mode === 'view' || stage.current) paintModeline();
  };
  const onEscape = (e) => {
    if (onWindowKey(e)) return;
    if (forSecond(e)) return;
    if (e.isComposing) return;
    if (capture && (e.metaKey || e.ctrlKey) && e.key === 'Enter') {
      if (e.isComposing) return;
      e.preventDefault();
      capture.save();
      return;
    }
    if (capture && e.key === 'Escape' && (e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      capture.hide();
      return;
    }
    if (e.key !== 'Escape') {
      if (!e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey) doubleEsc.reset();
      return;
    }
    if (dialogEl.open || !cmdForm.hidden || stage.current || noteHeader.menuOpen()) return;
    if (mode === 'edit') {
      if (doubleEsc.press()) {
        e.preventDefault();
        e.stopPropagation();
        enqueue(exitEdit);
      }
      return;
    }
    // in the view there is nothing to back out of: Esc Esc only ever leaves the editor
  };
  const onDocumentPaste = (e) => {
    if (e.defaultPrevented || capture) return;
    if (mode === 'edit' && !stage.current) return;
    if (dialogEl.open || document.querySelector('dialog[open]')) return;
    const items = [...(e.clipboardData?.items || [])];
    const imgItem = items.find((it) => it.kind === 'file' && it.type.startsWith('image/'));
    const file = imgItem?.getAsFile() || [...(e.clipboardData?.files || [])].find((f) => f.type.startsWith('image/'));
    if (file) {
      e.preventDefault();
      void pasteImageAsNote(file);
      return;
    }
    const plain = e.clipboardData?.getData('text/plain') || '';
    if (!plain) {
      e.preventDefault();
      void pasteImageAsNote(null);
    }
  };
  document.addEventListener('keydown', onEscape, true);
  document.addEventListener('keydown', onKey);
  document.addEventListener('paste', onDocumentPaste);
  stageEl.addEventListener('scroll', onScroll);
  viewEl.addEventListener('scroll', onScroll); // the note scrolls in its own area, not the page
  // A menu item pressed while a dialog is open is ignored; otherwise it takes its place in the queue.
  const fromMenu = (action, inCapture = false, start = enqueue) => () => {
    if (capture && !inCapture) return;
    if (!isFocused()) return; // the menu is for the pane with the focus
    if (!dialogEl.open) start(action);
  };
  // Coqui's events (a script's `(display :toast ...)`): one channel, each topic to what shows it
  const events = createEvents(listen);
  if (!pane) wireDisplay(events, { modelineToast: (text, opts) => paintModeline.toast(text, opts) });
  events.on('chromium', () => sidebar.refreshIf('sidebar.chromium'));
  events.on('vault', (payload) => {
    void refreshSidebar();
    if (!capture && payload && payload.noteId) void reloadIfTouched([{ id: payload.noteId }]);
    // an MCP client wrote a note: the modeline says so, and opens it when pressed
    if (!capture && !pane && payload?.by === 'mcp' && payload.action) {
      paintModeline.notice(mcpNotice(payload), {
        icon: 'plugs-connected',
        onClick: payload.action === 'deleted' ? null : () => enqueue(() => openById(payload.noteId)),
      });
    }
  });
  // The backend's messages this page listens for: what each one does. Every one is taken away again in teardown.
  const LISTENERS = [
    // the menu
    ['new-note', fromMenu(newNote, false, startNote)],
    ['remove-thought-blocks', fromMenu(removeThoughts)],
    ['new-chat', fromMenu(newChat)],
    ['new-repl', fromMenu(openRepl)],
    ['save-note', fromMenu(capture ? () => capture.save() : saveNote, true)],
    ['save-note-as', fromMenu(async () => saveNoteAs())],
    ['clone', fromMenu(cloneNote)],
    ['lock-note', fromMenu(lockNote)],
    ['note-password', fromMenu(changeNotePassword)],
    ['remove-lock', fromMenu(removeLock)],
    ['edit-note', fromMenu(async () => editNote())],
    ['side-by-side', fromMenu(async () => void toggleSplit())],
    ['copy-note', fromMenu(copyNote)],
    ['find', fromMenu(async () => find(), true)],
    ['find-replace', fromMenu(async () => find({ replace: true }), true)],
    ['find-next', fromMenu(async () => findOnward(false), true)],
    ['find-previous', fromMenu(async () => findOnward(true), true)],
    ['find-selection', fromMenu(async () => find({ fromSelection: true }), true)],
    ['extract-transclude', fromMenu(async () => !editEl.hidden && extract('transclude'))],
    ['extract-link', fromMenu(async () => !editEl.hidden && extract('link'))],
    // File ▸ Save: a scratch vault asks where to keep it and for a passphrase; a saved vault just saves the note.
    ['save', fromMenu(async () => (capture ? capture.save() : scratch ? openSaveAs() : save()), true)],
    ['export-html', fromMenu(exportHtml)],
    ['import-file', fromMenu(async () => importFromMenu(false))],
    ['import-folder', fromMenu(async () => importFromMenu(true))],
    // files dropped on the window: the page on show takes them, but for those dropped on the Library's dropzone. A drop
    // of no file may be a DOI link (see `dragged_doi`)
    ['tauri://drag-drop', ({ payload }) => {
      const paths = payload?.paths ?? [];
      if (capture || pane || inHiddenFrame() || document.querySelector('dialog[open]')) return; // the first pane says whose it is
      const over = panes?.page() && panes.frame().getBoundingClientRect();
      const [x, y] = [(payload?.position?.x ?? -1) / devicePixelRatio, (payload?.position?.y ?? -1) / devicePixelRatio];
      if (over && x >= over.left && x <= over.right && y >= over.top && y <= over.bottom) {
        return void panes.page().drop(paths, { x: (x - over.left) * devicePixelRatio, y: (y - over.top) * devicePixelRatio });
      }
      if (!paths.length) void enqueue(startDoi);
      else if (!libraryTakes(payload.position)) void enqueue(() => dropFiles(paths, payload.position));
    }],
    ['transcribe:progress', ({ payload }) => {
      if (hearing.has(payload?.path)) setMessage(`Transcribing ${fileName(payload.path)}… ${payload.done} done`);
    }],
    ['delete-note', fromMenu(deleteNote)],
    ['delete-vault', fromMenu(deleteVault)],
    ['paste-image', fromMenu(async () => {
      if (mode === 'edit' && view && !stage.current) await insertClipboardImage(view, null);
      else await pasteImageAsNote(null);
    })],
    // what goes on in the vault
    ['repl:chat', ({ payload }) => enqueue(() => repl.onReplChat(payload))],
    ['model:changed', () => void paintModelBar()],
    ['chat:updated', ({ payload }) => {
      if (payload && payload.noteId === note.id) void chat.refreshChatFromBackend();
    }],
  ];
  const listening = LISTENERS.map(([name, handler]) => listen(name, handler));
  if (!capture) listening.push(listen('session:notes-changed', () => enqueue(async () => {
    void refreshSidebar();
    const fresh = await call('get_note', { id: note.id });
    if (!fresh && everSaved) await showBlank();
    else if (fresh && mode === 'view') { applySaved(fresh); await paintView(); }
  })));
  const dayTimer = capture ? 0 : setInterval(dayTurned, 60_000);
  const onVisible = () => { if (document.visibilityState === 'visible') dayTurned(); };
  if (!capture) document.addEventListener('visibilitychange', onVisible);
  // a press in a pane, or the keyboard come to it, is what gives it the focus; the sidebar is of neither
  const onPaneUse = (e) => {
    if (pane) pane.focused();
    else if (panes?.onSecond() && [viewEl, editEl, stageEl, chatSide.el, modeline, cmdForm].some((part) => part.contains(e.target))) panes.focus(false, false);
  };
  for (const name of ['pointerdown', 'focusin']) document.addEventListener(name, onPaneUse, true);
  const offSettings = pane || capture ? () => {} : whenSettingsApplied((fields) => panes.page()?.applySettings(fields));
  teardown = () => {
    panes?.drop(true);
    offSettings();
    for (const name of ['pointerdown', 'focusin']) document.removeEventListener(name, onPaneUse, true);
    clearTimeout(autosaveTimer);
    clearInterval(dayTimer);
    document.removeEventListener('visibilitychange', onVisible);
    if (!pane) sidebar.dispose();
    for (const off of listening) off.then((f) => f());
    if (onCaptureInput) root.removeEventListener('input', onCaptureInput);
    if (onCaptureKey) root.removeEventListener('keydown', onCaptureKey);
    events.dispose();
    locks.dispose();
    repl.dispose();
    chat.dropLlmComposer();
    document.removeEventListener('keydown', onEscape, true);
    document.removeEventListener('keydown', onKey);
    releaseHeld();
    document.removeEventListener('paste', onDocumentPaste);
    document.removeEventListener('click', onExternalLink);
    document.removeEventListener('auxclick', onExternalLink);
    if (inSession) window.removeEventListener('message', onSessionMessage);
    viewEl.removeEventListener('scroll', onScroll);
    stageEl.removeEventListener('scroll', onScroll);
    stage.close();
    writeOn.giveUp();
    dictation.giveUp();
    if (view) view.destroy();
    teardown = null;
  };

  if (!capture && !pane) void call('lock_close', { noteId: null }).catch(() => {}); // a page that starts again has no note open
  if (capture) enterEdit();
  else { paintView().then(paintModeline); refreshSidebar(); }
  // the settings say what the window opens on; it lands there unless something was opened meanwhile
  const settled = loadSettings().catch(() => null);
  // a notice the page was started with (a vault's warning, why the last one closed) outlives the landing, which shows a
  // note and so clears the message line
  if (!capture && !pane) void settled.then(() => enqueue(async () => {
    if (!everSaved && isBlank() && mode === 'view' && !stage.current) {
      await land();
      if (notice) setMessage(notice);
    }
  }));
  if (notice) setMessage(notice);
  if (capture) {
    root.classList.add('capture-note');
    // Capture's view shares rendering, while editing uses exactly the main page's editor and formatting toolbar.
    aside.hidden = true;
    metaEl.hidden = true;
    headerEl.hidden = true;
    modeline.hidden = true;
    onCaptureInput = () => { syncFromEditor(); capture.changed(!isBlank()); };
    onCaptureKey = () => queueMicrotask(onCaptureInput);
    root.addEventListener('input', onCaptureInput);
    root.addEventListener('keydown', onCaptureKey);
  }
  // the notes the app used to ship that you had edited are kept as your own: say so, once
  if (!capture && !pane) void call('retired_kept').then((kept) => {
    if (Array.isArray(kept) && kept.length) {
      setMessage(`The app no longer keeps its themes, fonts and panels as notes. Kept as your own, because you edited them: ${kept.join(', ')}`);
    }
  }, () => {});
  return {
    prepare: () => enqueue(async () => {
      if (panes && !(await panes.settle())) return false;
      syncFromEditor();
      return save();
    }),
    logout: (options) => enqueue(async () => { syncFromEditor(); return lockVault(options); }),
    content: () => { syncFromEditor(); return note.content; },
    blank: () => { syncFromEditor(); return isBlank(); },
    focus: () => { if (mode === 'view') enterEdit(); else { view?.focus(); if (view && vimMode !== 'insert') Vim.handleKey(getCM(view), 'i', 'user'); } },
    preview: () => enqueue(async () => { if (mode === 'edit') await exitEdit(); else enterEdit(); return mode; }),
    saveCapture: () => enqueue(async () => {
      syncFromEditor();
      if (isBlank()) return true;
      const ok = await save();
      if (ok) await call('session_note_changed', { noteId: note.id });
      return ok;
    }),
    setBusy: (busy) => { savingCapture = busy; setEditable(!busy); for (const button of toolbar.querySelectorAll('button')) button.disabled = busy; },
    pasteImage: (file = null) => (panes?.active() ? panes.active().pasteImage(file) : pasteImageAsNote(file)),
    dispose: () => teardown?.(),
    ...actions,
    // for the first pane, of the second
    sync: () => enqueue(sync),
    leaving,
    focusPane,
    setFocused: (on) => { paneFocused = on; document.documentElement.toggleAttribute('data-pane-focused', on); },
    begin: ({ title, ...left }) => enqueue(async () => {
      await take({ ...left, editing: false });
      if (title) await openNote(title);
    }),
    key: (e) => { onKey(e); },
    drop: (paths, position) => enqueue(() => (paths.length ? dropFiles(paths, position) : startDoi())),
    vaultIs: (path) => { scratch = false; vaultPath = path; paintModeline(); },
    applySettings,
    // for the second pane, of the first: asked, and not waited for but where it says so (panes.js)
    forPane: panes && {
      ui,
      sidebar,
      lock: actions.lock,
      changed: () => void enqueue(sync),
      settle: () => enqueue(async () => { syncFromEditor(); return save(); }),
      attach: panes.attach,
      focused: () => { if (!panes.onSecond()) panes.focus(true, false); },
      open: (dir, title) => enqueue(() => panes.open(dir, title)),
      close: () => enqueue(() => panes.close(true)),
      only: () => enqueue(() => panes.only()),
      windowKey: panes.windowKey,
      saveAs: () => enqueue(() => openSaveAs()),
      lockVault: () => enqueue(() => lockVault()),
      deleteVault: () => enqueue(() => deleteVault()),
      applySettings,
      used: () => locks.used(),
      opened: (id) => locks.opened(id),
    },
  };
}
