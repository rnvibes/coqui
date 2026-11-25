import { showBackups } from './backups.js';
import { showExport } from './html-export.js';
import { askChange, askLock, askRemove, buildOpenBar, buildUnlock, keepDrawn } from './locked.js';
import { isBlankDraft } from './draft.js';
import { mergeNotes, sameNote } from './note-merge.js';
import { bindingOf, taskOf } from './bound-value.js';
import { buildAside } from './aside.js';
import { contentTypes, noteType, isMarkupType } from './content-types.js';
import { invoke } from '@tauri-apps/api/core';
import katex from 'katex';
import 'katex/dist/katex.min.css';
import { renderCharts } from './charts.js';
import { renderMath } from './math.js';
import { highlightBlocks } from './lang/code.js';
import { showFullScreenError } from './full-screen-error.js';
import { listen } from '@tauri-apps/api/event';
import { open as openDialog, save as saveDialog } from '@tauri-apps/plugin-dialog';
import { EditorView, basicSetup } from 'codemirror';
import { EditorState, Compartment, Prec } from '@codemirror/state';
import { keymap } from '@codemirror/view';
import { vim, Vim, getCM } from '@replit/codemirror-vim';

import { el, icon } from './dom.js';
import { tagsEditor } from './tags.js';
import { addImageThumbs } from './image-thumb.js';
import { addImportButtons } from './import-button.js';
import { addBakeButtons } from './bake-button.js';
import { buildFeedBar, isFeed } from './feed-bar.js';
import { buildModelBar, isModel } from './model-bar.js';
import { straightQuotes } from './quotes.js';
import { addLogInputs } from './log-input.js';
import { pathCompletion } from './path-complete.js';
import { acceptCompletion } from '@codemirror/autocomplete';
import { createStage } from './stage.js';
import { openExtract, transcludeOf } from './extract.js';
import { openModelSetup } from './model-setup.js';
import { SETTINGS_TITLE, applySettings, isFontSetting, loadFontSettings, loadSettings, nameDefaultFonts, refreshThemeIfActive } from './settings.js';
import { DoubleEsc } from './double-esc.js';
import { lineChanges } from './prettify.js';
import { languageFor } from './lang/language.js';
import { thumbnailPreviews } from './lang/thumbnails.js';
import { INLINE_FORMATS, INLINE_WIDGETS, BLOCK_WIDGETS, applyWidget, formatTitle, toggleInline, widgetTitle } from './inline-format.js';
import { buildChatComposer } from './chat-composer.js';
import { createChatStream } from './chat-stream.js';
import { createEvents } from './events.js';
import { wireDisplay } from './display.js';
import { buildReplComposer } from './repl-composer.js';
import { removeThoughtBlocks } from './thoughts.js';
import { setCalendarState, wireCalendars } from './calendar.js';
import { createSidebar } from './sidebar.js';
import { createNoteHeader, noteIcon } from './note-header.js';
import { createChatHeader, createChatSide } from './chat-side.js';
import { createModeline } from './modeline.js';

const LOCKABLE = ['text/vnd.coqui', 'text/markdown', 'text/plain']; // as locked.rs has them, which has the last word
const CHAT_TEMPLATE = '@:/template/chat';

let teardown = null;

/**
 * The one page: a single note. View mode shows it fully rendered; `i` opens
 * the editor, Esc Esc (a double click) returns to the view. Notes are saved on
 * leaving edit mode and with `:w`.
 */
export function showNote(root, status, onLock, notice = '') {
  if (teardown) teardown();
  root.replaceChildren();

  /** `invoke`, except that a failure after which the vault is closed takes over the window: with no
   *  vault there is no note page to show the error on. */
  async function call(command, args) {
    try {
      return await invoke(command, args);
    } catch (e) {
      const closed = await invoke('status').then((st) => st.mode === 'none', () => false);
      if (closed) showFullScreenError(root, e);
      throw e;
    }
  }

  // the app opens on a blank note: nothing is kept until it has something in it (see `isBlank`)
  const note = { id: crypto.randomUUID(), title: '', content_type: noteType(), media: false, tags: [], fields: [], content: '' }; // see putOnPage
  let mode = 'view'; // 'view' or 'edit'
  let vimMode = 'normal';
  let scratch = status.mode === 'scratch';
  let vaultPath = status.path || null; // where the open vault is saved, once it is
  let everSaved = false;
  let base = null; // the note as the vault had it when the page last read or saved it, with its `revision`
  let promise = null; // the title of a note started from a missing link, until it is saved
  let prefab = null; // a day's journal as it was made ({ title, content, tags, fields }), until something is written in it
  let view = null;
  const doubleEsc = new DoubleEsc();
  const doubleAlt = new DoubleEsc(); // the same quick double press, for Alt

  // ---- elements -----------------------------------------------------------
  const viewEl = el('div', '', { id: 'note-view' });
  // the note as it is read: what Coqui puts above it, the page, and what Coqui puts under it (the prompt box of a chat or a
  // REPL), all one page that scrolls together
  const noteEl = el('note');
  const headerEl = el('header');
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
  for (const [value, label] of contentTypes()) typeSelect.append(el('option', `${label} [${value}]`, { value }));
  const typeLabel = el('label', 'Type:', { className: 'meta-label' });
  typeSelect.id = 'note-type';
  typeLabel.htmlFor = 'note-type';

  const tags = tagsEditor(() => note.tags, () => paintModeline(), { label: false });
  const tagsLabel = el('span', 'Tags:', { className: 'meta-label' });

  const toolbar = el('div', '', { className: 'note-edit-toolbar' });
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
  editEl.append(toolbar, editorHost, mediaEl, metaEl);
  const { aside, rail, panel } = buildAside('left');
  const chatSide = createChatSide({
    draw: (id) => call('draw_component', { location: 'sidebar.chats.settings', note: id }),
    onChange: (e) => onBoundChange(e),
    onTitle: (id) => titleChat(id),
  });
  const noteHeader = createNoteHeader({
    host: headerEl,
    viewEl,
    textEl: bodyEl,
    canEdit: () => !isReplNote() && note.lock !== 'locked',
    onEdit: () => enqueue(async () => editNote()),
    menuItems: noteMenuItems,
  });
  const chatHeader = createChatHeader({
    host: noteHeader.slot,
    onSetup: () => enqueue(() => setupModel({ chat: note.id })),
    onModel: () => enqueue(() => chooseModel(note.id)),
  });
  root.append(aside, viewEl, editEl, stageEl, chatSide.el, cmdForm, message, modeline);

  const sidebar = createSidebar({
    aside,
    rail,
    panel,
    call,
    decorate: (target) => decorate(target),
    getCurrentId: () => note.id,
    onOpen: (id) => enqueue(() => openById(id)),
    onLink: (e) => onLinkClick(e),
    onFile: (entry) => enqueue(() => stage.viewFile(entry)),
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
    showMain: (html, opts) => stage.showPanel(html, opts),
    getDialog: () => dialogEl,
    onNewRepl: () => enqueue(() => openRepl()),
    onNewChat: () => enqueue(() => newChat()),
    setMessage: (text) => setMessage(text),
  });
  const refreshSidebar = () => sidebar.refresh();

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
      const heading = container.querySelector(`[id="${id.replace(/"/g, '\\"')}"]`);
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
    if (saved.title === SETTINGS_TITLE) applySettings(saved.fields);
    if (isFontSetting(saved)) void loadFontSettings();
    refreshThemeIfActive(saved);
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
    // the history is part of the basic setup: taken out and put back, it starts empty
    view.dispatch({
      changes: { from: 0, to: view.state.doc.length, insert: text },
      ...(keepCursor ? {} : { selection: { anchor: 0 } }),
      ...(fresh ? { effects: setup.reconfigure([]) } : {}),
    });
    if (fresh) view.dispatch({ effects: setup.reconfigure(basicSetup) });
  }

  /**
   * Make `n` the note on the page: the one place that says what a note on the page is. `saved` is whether the vault
   * has it; `promised` the title of the missing link it was started from; `prefab` a day's journal as it was made.
   */
  function putOnPage(n, { saved, promised = null, prefab: made = null, keepCursor = false }) {
    const fresh = note.id !== n.id || (note.lock ?? null) !== (n.lock ?? null); // what was open is not to be undone back to
    note.lock = n.lock ?? null;
    note.id = n.id;
    note.title = n.title ?? '';
    note.content_type = n.content_type || noteType();
    note.media = Boolean(n.media);
    note.content = n.content ?? '';
    note.tags = n.tags ?? [];
    note.fields = (n.fields ?? []).map(fieldShape);
    everSaved = saved;
    if (note.lock === 'open') openIds.add(note.id);
    base = saved ? snapshot(n.revision) : null;
    promise = promised;
    prefab = made;
    setEditorText(note.content, { keepCursor, fresh });
    titleInput.value = note.title;
  }

  /** The note on the page, as it is now. */
  const snapshot = (revision = null) => ({ id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: [...note.tags], fields: note.fields.map((f) => ({ ...f })), revision });

  /** A note that is not in the vault yet, with nothing in it. */
  const blankNote = (title = '') => ({ id: crypto.randomUUID(), title, content_type: noteType(), media: false, content: '', tags: [], fields: [] });

  /** The page in view mode, drawn again: how every way back to the view ends. */
  async function showInView({ sidebar: refreshList = true } = {}) {
    mode = 'view';
    setEditable(false);
    editEl.hidden = true;
    viewEl.hidden = false;
    if (document.activeElement) document.activeElement.blur();
    doubleEsc.reset();
    setMessage('');
    await paintView();
    paintModeline();
    if (refreshList) await refreshSidebar();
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
    queue = queue.then(action).catch((e) => setMessage(String(e)));
    return queue;
  }

  // ---- modeline -----------------------------------------------------------
  const paintModeline = createModeline({
    host: modeline,
    refresh: () => paintChatHeader(),
    getState: () => ({ note, mode, vimMode, scratch, view, stage, stageEl, viewEl, side: hasChatSide() ? (chatSide.folded() ? 'folded' : 'open') : null }),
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
    setLanguage();
  });

  titleInput.addEventListener('input', () => {
    note.title = titleInput.value;
    paintModeline();
  });

  // ---- fields -------------------------------------------------------------
  // a field as the page keeps it: `when` is what the backend says of a time of day, `floating` or its zone
  const fieldShape = (f) => ({ name: f.name, text: f.text, when: f.when ?? null });

  // What is not built yet, said in red where it would be, with the decision it waits for.
  const FLOATING_TODO =
    'not implemented: the zone button (it shows after hovering 3 seconds) and its zone picker. ' +
    'Decision required: adding a zone keeps the reading (15:00 here becomes 15:00 there) rather than converting the moment (15:00 here becomes 18:00 there). ' +
    "Also not implemented: a change of this computer's zone while the app is open is noticed only when the vault is next opened.";
  const ZONED_TODO =
    'not implemented: decision required: a date-time control cannot show this time in your own zone; it edits the reading in the time’s zone and keeps the zone.';

  // The (:key value) of the field being edited, in the modeline's toast while its inputs have focus.
  let fieldToast = null;
  function sayField(key, value) {
    fieldToast = key ? paintModeline.toast(`(:${key}${value ? ` ${value}` : ''})`, { sticky: true }) : (paintModeline.clearToast(fieldToast), null);
  }
  function unsayField() {
    paintModeline.clearToast(fieldToast);
    fieldToast = null;
  }
  // an expression's quotes are straight, whatever macOS made of them; the caret stays where it is
  fieldsEl.addEventListener('input', (e) => {
    const box = e.target;
    if (!box.classList?.contains('field-value')) return;
    const plain = straightQuotes(box.value);
    if (plain === box.value) return;
    const { selectionStart, selectionEnd } = box;
    box.value = plain;
    box.setSelectionRange(selectionStart, selectionEnd);
  }, true);

  function paintFields() {
    fieldsEl.replaceChildren();
    note.fields.forEach((f, index) => {
      const input = el('input', '', { type: 'text', value: f.text, className: 'field-value', autocomplete: 'off' });
      input.addEventListener('input', () => {
        f.text = input.value;
        sayField(f.name, f.text);
      });
      input.addEventListener('focus', () => sayField(f.name, f.text));
      input.addEventListener('blur', unsayField);
      const label = el('span', `${f.name}:`, { className: 'field-name' });
      const remove = el('button', '', { type: 'button', title: 'Remove field', ariaLabel: 'Remove field' });
      remove.append(icon('trash-simple'));
      remove.addEventListener('click', () => {
        note.fields.splice(index, 1);
        paintFields();
      });
      const actions = el('span', '', { className: 'field-actions' });
      actions.append(remove);
      if (f.when) {
        actions.append(' ', el('span', f.when, { className: 'field-when' }));
      }
      fieldsEl.append(label, input, actions);
      if (f.when) {
        fieldsEl.append(el('div', f.when === 'floating' ? FLOATING_TODO : ZONED_TODO, { className: 'not-implemented' }));
      }
    });

    const nameIn = el('input', '', { type: 'text', placeholder: 'Key', className: 'field-key', autocomplete: 'off' });
    const valueIn = el('input', '', { type: 'text', placeholder: 'Value', className: 'field-value', autocomplete: 'off' });
    const add = el('button', '', { type: 'button', title: 'New field', ariaLabel: 'New field' });
    add.append(icon('plus'));
    const doAdd = () => {
      const name = nameIn.value.trim();
      if (!name) return;
      const existing = note.fields.find((f) => f.name === name);
      if (existing) existing.text = valueIn.value;
      else note.fields.push({ name, text: valueIn.value });
      paintFields();
      fieldsEl.querySelector('input[placeholder="Key"]').focus();
    };
    add.addEventListener('click', doAdd);
    nameIn.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        valueIn.focus();
      }
    });
    valueIn.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        doAdd();
      }
    });
    const addActions = el('span', '', { className: 'field-actions' }); // the same cell as a field's trash button
    addActions.append(add);
    const sayAdd = () => {
      const k = nameIn.value.trim();
      sayField(k, valueIn.value);
    };
    nameIn.addEventListener('input', sayAdd);
    valueIn.addEventListener('input', sayAdd);
    for (const input of [nameIn, valueIn]) {
      input.addEventListener('focus', sayAdd);
      input.addEventListener('blur', unsayField);
    }
    fieldsEl.append(nameIn, valueIn, addActions);
  }

  // ---- toolbar ------------------------------------------------------------
  function applyFormat(fmt) {
    if (!view) return;
    const { from, to } = view.state.selection.main;
    const change = toggleInline(view.state.doc.toString(), from, to, fmt);
    view.dispatch({ changes: change.changes, selection: change.selection });
    view.focus();
  }
  function applyBlockWidget(w) {
    if (!view) return;
    const { from, to } = view.state.selection.main;
    const change = applyWidget(view.state.doc.toString(), from, to, w);
    view.dispatch({ changes: change.changes, selection: change.selection });
    view.focus();
  }
  /** A toolbar button: an icon, a tooltip, and what it does to the editor's selection, which pressing it keeps. */
  function toolbarButton(item, title, onClick) {
    const b = el('button', '', { type: 'button', title });
    b.setAttribute('aria-label', item.title);
    b.append(el('i', '', { className: `ph ${item.icon}` }));
    b.tabIndex = -1; // the editor is the first stop; the toolbar is for the pointer
    b.addEventListener('mousedown', (e) => e.preventDefault()); // keep the editor's selection
    b.addEventListener('click', () => onClick(item));
    toolbar.append(b);
  }
  for (const fmt of INLINE_FORMATS) toolbarButton(fmt, formatTitle(fmt), applyFormat);
  for (const fmt of INLINE_WIDGETS) toolbarButton(fmt, formatTitle(fmt), applyFormat);
  for (const w of BLOCK_WIDGETS) toolbarButton(w, widgetTitle(w), applyBlockWidget);

  // Extract: the selection becomes a note of its own (in a modal, tagged with this note), and is replaced here
  // by a transclusion of it. Only the new note is saved; this one is saved as it always is.
  async function extract(kind = 'transclude') {
    if (!view || dialogEl.open) return;
    const { from, to } = view.state.selection.main;
    const text = view.state.sliceDoc(from, to);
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
        const insert = kind === 'link' ? `[[${title}]]` : transcludeOf(title);
        view.dispatch({ changes: { from, to, insert }, selection: { anchor: from + insert.length } });
        view.focus();
        void refreshSidebar();
      },
    });
  }
  const extractButton = el('button', '', { type: 'button', ariaLabel: 'Extract', title: 'Move the selected text into a new note, and transclude it here' });
  extractButton.addEventListener('mousedown', (e) => e.preventDefault()); // keep the editor's selection
  extractButton.addEventListener('click', () => enqueue(extract));
  extractButton.append(icon('hand-withdraw'));
  toolbar.append(extractButton);

  // ---- saving -------------------------------------------------------------
  function syncFromEditor() {
    if (view) note.content = view.state.doc.toString();
  }

  function isBlank() {
    // a day's journal nobody has written in is not worth a row either
    const untouched = prefab && sameNote(note, { ...prefab, content_type: note.content_type });
    return untouched || isBlankDraft(note, promise);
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

  /** Save the note; a blank note that was never saved is not worth a row, and one with nothing changed is not saved again. */
  async function save() {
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
    try {
      let saved;
      try {
        saved = await saveOver();
      } catch (e) {
        if (!CHANGED_SINCE.test(String(e))) throw e;
        saved = await saveTogether();
        if (!saved) return false;
      }
      everSaved = true;
      base = saved;
      promise = null;
      prefab = null;
      setMessage(saved.copied ? `Yours was kept as “${saved.copied}”.` : '');
      // a note saved with no title is given one (`Note`, `Note/1`, ...): show the name it has
      if (saved.title && saved.title !== note.title.trim()) {
        note.title = saved.title;
        titleInput.value = saved.title;
      }
      void refreshSidebar(); // a new note, or a new title, changes the list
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
      if (note.lock === 'open') draw(note.id);
      return true;
    } catch (e) {
      setMessage(String(e));
      return false;
    }
  }

  // ---- view and edit ------------------------------------------------------
  /** What a drawn page needs once it is in the document. */
  function decorate(target) {
    renderMath(target, katex.render);
    highlightBlocks(target);
    renderCharts(target);
    addImportButtons(target, (noteId, at) => enqueue(() => importImage(noteId, at)));
    addImageThumbs(target, call);
    addBakeButtons(target, (noteId, at) => enqueue(() => bakeScript(noteId, at)));
    addLogInputs(target, (noteId, text) => enqueue(() => logEntry(noteId, text)));
    wireUiWidgets(target);
    nameDefaultFonts(target);
    wireCalendars(target, {
      getNote: () => ({ ...note, everSaved }),
      call,
      decorate,
      setMessage,
      dialogEl,
      refreshSidebar,
    });
  }

  function wireUiWidgets(root) {
    for (const tabs of root.querySelectorAll('.ui-tabs')) {
      if (tabs.dataset.wired) continue;
      tabs.dataset.wired = '1';
      const activate = (btn) => {
        const idx = btn.getAttribute('data-tab-index');
        if (idx === null) return;
        const bar = btn.parentElement;
        if (bar) {
          for (const b of bar.querySelectorAll('.ui-tab-btn')) {
            const on = b === btn;
            b.classList.toggle('active', on);
            b.setAttribute('aria-selected', on ? 'true' : 'false');
          }
        }
        for (const p of tabs.children) {
          if (p.classList?.contains('ui-tab-panel')) {
            p.hidden = p.getAttribute('data-tab-panel') !== idx;
          }
        }
      };
      tabs.addEventListener('click', (e) => {
        const btn = e.target.closest?.('.ui-tab-btn');
        if (btn && tabs.contains(btn)) activate(btn);
      });
      tabs.addEventListener('keydown', (e) => {
        if (e.key !== 'Enter' && e.key !== ' ') return;
        const btn = e.target.closest?.('.ui-tab-btn');
        if (btn && tabs.contains(btn)) {
          e.preventDefault();
          activate(btn);
        }
      });
    }
    for (const sp of root.querySelectorAll('.ui-spoiler')) {
      if (sp.dataset.wired) continue;
      sp.dataset.wired = '1';
      sp.addEventListener('click', () => sp.classList.toggle('revealed'));
      sp.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          sp.classList.toggle('revealed');
        }
      });
    }
  }

  /** Enter in the box of an interstitial log: the backend files the text under the current minute; this page follows. */
  async function logEntry(noteId, text) {
    if (noteId === note.id) {
      prefab = null; // the day has something in it now
      syncFromEditor();
      if (!(await save())) return;
    }
    try {
      const changed = await call('log_entry', { noteId, text });
      if (changed.id === note.id) applySaved(changed);
      setMessage('');
    } catch (e) {
      setMessage(String(e));
    }
    await paintView();
    paintModeline();
    viewEl.querySelector('input[data-log-note][data-log-focus]')?.focus();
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

  let paintTicket = 0;
  async function paintView() {
    const ticket = ++paintTicket;
    headerEl.querySelector('.note-open')?.remove();
    if (note.lock === 'open') headerEl.append(buildOpenBar(() => enqueue(lockNow)));
    try {
      if (note.lock === 'locked') bodyEl.replaceChildren(buildUnlock(openLocked));
      else {
        const html = await call('render', { content: note.content, contentType: note.content_type, noteId: note.id });
        if (ticket !== paintTicket) return; // a newer paint has started; this answer is old
        bodyEl.innerHTML = html;
        decorate(bodyEl);
      }
      if (turnHere()) bodyEl.append(...(note.content === llmTurn.before ? llmTurn.boxes : llmTurn.boxes.slice(1)));
    } catch (e) {
      if (ticket !== paintTicket) return;
      bodyEl.textContent = '';
      setMessage(String(e));
    }
    paintLlmComposer();
    noteHeader.paint(note.id);
    paintHeaderTitle();
    paintChatHeader();
    void paintChatSide();
    paintReplComposer();
    paintFeedBar();
    void paintModelBar();
    if (mode === 'view' && !viewEl.hidden && !stage.current) {
      const active = document.activeElement;
      const inAppInput = active && active !== document.body && !viewEl.contains(active) && !active.closest('aside');
      if (!inAppInput) viewEl.querySelector('input[data-log-note][data-log-focus]')?.focus();
    }
  }

  // A feed note: the bar under it fetches the feed. The backend does the fetching and writes what is new as notes; this page
  // reads the feed note again, which says when it was fetched and how it went.
  function paintFeedBar() {
    footerEl.querySelector('.feed-bar')?.remove();
    if (mode !== 'view' || stage.current || !isFeed(note)) return;
    footerEl.prepend(buildFeedBar(note, () => enqueue(() => refreshFeed())));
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

  // A REPL note: its text is the log, and the box under it runs an input (see repl_note.rs). What was run is kept here,
  // by note, so the up arrow still finds it after the page repaints. `lastTitle` is the note that was open before.
  const isReplNote = () => note.content_type === 'vnd.note-repl';
  const replHistory = new Map();
  let activeReplComposer = null;
  let lastTitle = null;

  function paintReplComposer() {
    activeReplComposer?.destroy();
    activeReplComposer = null;
    footerEl.querySelector('.repl-composer')?.remove();
    const isRepl = mode === 'view' && !stage.current && isReplNote();
    viewEl.classList.toggle('repl-note', isRepl);
    if (!isRepl) return;
    if (!replHistory.has(note.id)) replHistory.set(note.id, []);
    activeReplComposer = buildReplComposer({
      getPrompt: () => call('repl_prompt', { id: note.id, lastNote: lastTitle }),
      history: replHistory.get(note.id),
      onSubmit: (text) => enqueue(() => runRepl(text)),
    });
    footerEl.append(activeReplComposer.el);
    showChatNotice(); // a chat still going on is said again when the page is drawn again
  }

  // The chat this REPL started last, while it goes on: its notice stays above the prompt, follows what the model is doing,
  // and goes when the chat answers, which the backend has by then added to the log (see chat_jobs.rs).
  let replChat = null; // { handle, title, replNoteId, status, pieces, thought, startedAt }
  let replChatTimer = null;
  const CHAT_WORDS = { queued: 'waiting for the model', thinking: 'thinking…', responding: 'answering…' };
  /** The chat is over (or there is none): stop counting seconds. */
  /** The page says the model is at work (the aurora around the prompt box shows it) while a chat message or a REPL chat goes on. */
  function syncWorking() {
    chatSide.setSending(turnHere());
    document.documentElement.toggleAttribute('data-working', Boolean(llmTurn && llmTurn.state !== 'paused') || Boolean(replChat));
  }
  function endChat() {
    replChat = null;
    syncWorking();
    clearInterval(replChatTimer);
    replChatTimer = null;
  }
  function showChatNotice() {
    if (!replChat || !activeReplComposer || replChat.replNoteId !== note.id) return;
    // a question asked in a chat that goes on says so, and so does a new chat made because the last was nearly full
    const which = replChat.rolledOver ? ' (new: the last was nearly full)' : replChat.reused ? ' (same conversation)' : '';
    // a model can think for minutes: how many pieces it has given (about a token each) and for how long shows it is working
    const pieces = replChat.pieces ? `, ${replChat.pieces} tokens` : '';
    const seconds = Math.max(0, Math.round((Date.now() - replChat.startedAt) / 1000));
    // while it thinks, the end of the thought is shown: the thoughts are the wait, and are kept only if the chat says so
    const thought = replChat.status === 'thinking' && replChat.thought ? ` — ${replChat.thought}` : '';
    activeReplComposer.notice(`chat "${replChat.title}"${which}: ${CHAT_WORDS[replChat.status] || replChat.status}${pieces} (${seconds} s)${thought}`, { stay: true });
    // and the seconds go on while nothing else is said (the model reading its prompt, or waiting its turn)
    if (!replChatTimer) replChatTimer = setInterval(showChatNotice, 1000);
  }

  /** What the backend says of a chat a REPL started. */
  async function onReplChat({ handle, replNoteId, status, text }) {
    if (!replChat || replChat.handle !== handle) return;
    if (status === 'done') {
      endChat();
      if (!isReplNote() || note.id !== replNoteId || mode !== 'view') {
        activeReplComposer?.clearNotice();
        return;
      }
      // the answer is in the log now: read it, and draw the page again around what was being typed
      const typed = activeReplComposer?.value() ?? '';
      const fresh = await call('get_note', { id: note.id });
      if (fresh) {
        applySaved(fresh);
        await paintView();
        paintModeline();
        viewEl.scrollTop = viewEl.scrollHeight;
        activeReplComposer?.setValue(typed);
        activeReplComposer?.focus();
      }
      activeReplComposer?.clearNotice();
    } else if (status === 'not-found' || status === 'error') {
      const title = replChat.title;
      endChat();
      activeReplComposer?.error(`chat "${title}": ${status === 'not-found' ? 'the model was not found: ' : ''}${text}`);
    } else if (status === 'cancelled') {
      endChat();
      activeReplComposer?.clearNotice();
    } else if (status === 'thought') {
      replChat.thought = text;
      showChatNotice();
    } else {
      replChat.status = status;
      if (text) replChat.pieces = Number(text) || 0;
      showChatNotice();
    }
  }

  // anywhere on a REPL note's page is the input, as in a terminal (but not a link, or text being selected)
  viewEl.addEventListener('click', (e) => {
    if (!viewEl.classList.contains('repl-note') || !activeReplComposer) return;
    if (e.target.closest('a, button, input, textarea, summary') || !window.getSelection()?.isCollapsed) return;
    activeReplComposer.focus();
  });

  /** Run an input. Gives nothing when it worked, or the reason it did not (the box shows it and keeps the input). */
  async function runRepl(text) {
    syncFromEditor();
    if (!(await save())) return 'The note could not be saved first.';
    // (`save` leaves a REPL note that is only being viewed alone: its log is written by the backend, and a chat may have
    // added to it since the page last read it)
    let result;
    try {
      result = await call('repl_run', { id: note.id, input: text, lastNote: lastTitle });
    } catch (e) {
      return String(e);
    }
    applySaved(result.note);
    setMessage('');
    await paintView();
    paintModeline();
    void refreshSidebar();
    viewEl.scrollTop = viewEl.scrollHeight;
    activeReplComposer?.focus();
    // something the REPL says that is not part of the log: a chat started, or what the model is doing
    if (result.chat) {
      // a chat that goes on keeps its notice up until it answers
      endChat();
      replChat = { handle: result.chat.handle, title: result.chat.title, reused: Boolean(result.chat.reused), rolledOver: Boolean(result.chat.rolled_over), replNoteId: note.id, status: 'queued', pieces: 0, startedAt: Date.now() };
      syncWorking();
      showChatNotice();
    } else if (result.notice) {
      activeReplComposer?.notice(result.notice);
    }
    return null;
  }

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
    const base = note.title;
    for (let n = 1; n < 100; n++) {
      const why = await cloneTo(`${base}/${n}`);
      if (!why) return setMessage(`Cloned ${base}.`);
      if (!/already exists/.test(why)) return; // only a taken title is worth trying the next one for
    }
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

  /** `:repl`: a new REPL note, made from the template `@:/template/repl`. */
  async function openRepl() {
    syncFromEditor();
    if (!(await save())) return;
    let created;
    try {
      created = await call('new_from_template', { template: '@:/template/repl', title: '' });
    } catch (e) {
      return setMessage(`Could not make a REPL: ${e} (its template is @:/template/repl; :restore-initial-notes brings it back)`);
    }
    await showLoaded(created);
    void refreshSidebar();
    activeReplComposer?.focus();
  }

  const isLlmNote = () => note.content_type === 'vnd.note-chat';
  let activeChatComposer = null;

  // a chat, and the template new ones begin with, have a bar of settings and a header
  const hasChatSide = () => mode === 'view' && !stage.current && everSaved && (isLlmNote() || note.title === CHAT_TEMPLATE);
  const paintChatSide = () => chatSide.paint(hasChatSide() ? note.id : null);
  const paintChatHeader = () => chatHeader.paint(hasChatSide() ? note : null, isLlmNote());

  function dropLlmComposer() {
    activeChatComposer?.destroy();
    activeChatComposer?.el.remove();
    activeChatComposer = null;
  }

  function paintLlmComposer() {
    dropLlmComposer();
    const isChat = mode === 'view' && !stage.current && isLlmNote();
    viewEl.classList.toggle('llm-chat', isChat);
    prepareModel(isChat);
    if (!isChat) return;
    activeChatComposer = buildChatComposer({
      call,
      onSubmit: (text) => {
        if (llmTurn) {
          setMessage('Another chat is being answered. Stop it, or wait for it, to send this.');
          return false;
        }
        void enqueue(() => sendLlmMessage(text));
        return true;
      },
      onStop: () => controlTurn('stopping', 'llm_stop'),
      onPause: (paused) => controlTurn(paused ? 'paused' : 'running', 'llm_pause', { paused }),
      onRefreshSidebar: () => refreshSidebar(),
      setMessage,
    });
    // in the note's footer, after the last message: part of the page, not laid over it
    footerEl.append(activeChatComposer.el);
    if (turnHere()) activeChatComposer.setTurn(llmTurn.state);
    syncWorking();
  }

  // The answer being written: in which chat, and what it is doing. Not queued: the queue waits for the answer.
  let llmTurn = null; // { noteId, state, boxes, before }
  const turnHere = () => llmTurn?.noteId === note.id;
  function setTurn(turn) {
    llmTurn = turn;
    if (!turn || turnHere()) activeChatComposer?.setTurn(turn?.state);
    syncWorking();
  }
  async function controlTurn(state, command, args = {}) {
    const turn = llmTurn;
    if (!turn || turn.state === 'stopping') return;
    const was = turn.state;
    setTurn({ ...turn, state });
    try {
      await call(command, { noteId: turn.noteId, ...args });
    } catch (e) {
      if (llmTurn?.noteId === turn.noteId) setTurn({ ...turn, state: was });
      setMessage(String(e));
    }
  }

  // A turn the page itself sends streams into the page; one started from a REPL writes what the model has given so far into
  // the chat note, and tells the page (`chat:updated`) to read it again, keeping the box where you are typing.
  let chatRefresh = null; // the refresh in progress, and whether another was asked for meanwhile
  async function refreshChatFromBackend() {
    if (chatRefresh) {
      chatRefresh.again = true;
      return;
    }
    chatRefresh = { again: false };
    try {
      do {
        chatRefresh.again = false;
        if (turnHere() || !isLlmNote() || mode !== 'view' || stage.current) return;
        const id = note.id;
        const fresh = await call('get_note', { id });
        if (!fresh || turnHere() || note.id !== id || mode !== 'view') return;
        const atEnd = viewEl.scrollHeight - viewEl.scrollTop - viewEl.clientHeight < 120;
        applySaved(fresh);
        const html = await call('render', { content: note.content, contentType: note.content_type, noteId: note.id });
        if (turnHere() || note.id !== id) return;
        bodyEl.innerHTML = html;
        decorate(bodyEl);
        if (atEnd) viewEl.scrollTop = viewEl.scrollHeight;
      } while (chatRefresh.again);
    } catch (e) {
      setMessage(String(e));
    } finally {
      chatRefresh = null;
    }
  }

  /** A tool the model called wants to change a note: ask, and tell the backend the answer (Esc is no). */
  function askToolApproval(payload) {
    const dlg = el('dialog', '', { className: 'tool-approval-dialog' });
    const title = el('h3', `Approve tool write: ${payload.toolName}`);
    const desc = el('p', payload.summary || 'The tool requested to modify a note.');
    const actions = el('div', '', { className: 'tool-approval-actions' });
    const approveBtn = el('button', 'Approve', { type: 'button' });
    const rejectBtn = el('button', 'Reject', { type: 'button' });
    const finish = (approved) => {
      dlg.close();
      dlg.remove();
      void call('resolve_tool_approval', { id: payload.id, approved });
    };
    approveBtn.addEventListener('click', () => finish(true));
    rejectBtn.addEventListener('click', () => finish(false));
    dlg.addEventListener('cancel', (e) => {
      e.preventDefault();
      finish(false);
    });
    actions.append(approveBtn, ' ', rejectBtn);
    dlg.append(title, desc, actions);
    document.body.append(dlg);
    dlg.showModal();
  }

  /** Send a post. The queue waits for it to be sent, and not for the answer: the page can be left meanwhile. */
  async function sendLlmMessage(text) {
    syncFromEditor();
    if (!(await save())) return activeChatComposer?.setTurn(null);
    const userPreview = el('div', '', { className: 'llm-user-preview' });
    const streamBox = el('div', '', { className: 'llm-streaming' });
    bodyEl.append(userPreview, streamBox);
    const noteId = note.id;
    // the boxes are drawn again when the page is; the post only until the note's own text has it
    setTurn({ noteId, state: 'running', boxes: [userPreview, streamBox], before: note.content });
    const quoted = text
      .trim()
      .split('\n')
      .map((l) => (l.trim() ? `> ${l}` : '>'))
      .join('\n');
    try {
      userPreview.innerHTML = await call('render', { content: quoted, contentType: 'text/vnd.coqui', noteId });
      decorate(userPreview);
    } catch {
      userPreview.textContent = quoted;
    }
    viewEl.scrollTop = viewEl.scrollHeight;
    void answerTurn(noteId, text, streamBox);
  }

  async function answerTurn(noteId, text, box) {
    const stream = createChatStream({
      box,
      scroller: viewEl,
      render: (content) => call('render_chat_markdown', { content }),
      decorate,
    });
    const offs = []; // the listeners this turn adds, taken away when it ends however it ends
    let updated;
    let failure = '';
    try {
      offs.push(
        await listen('llm:stream', ({ payload }) => {
          if (payload?.noteId === noteId) stream.push(payload.kind, payload.text);
        }),
      );
      offs.push(
        await listen('llm:tool-approval', ({ payload }) => {
          if (payload?.noteId === noteId) askToolApproval(payload);
        }),
      );
      const answer = call('llm_chat', { noteId, prompt: text });
      // pressed before there was a turn to stop or hold: it is told now
      if (llmTurn.state === 'stopping') void call('llm_stop', { noteId });
      else if (llmTurn.state === 'paused') void call('llm_pause', { noteId, paused: true });
      updated = await answer;
    } catch (e) {
      failure = String(e);
    }
    stream.stop();
    for (const off of offs) off();
    await enqueue(async () => {
      setTurn(null);
      setMessage(failure);
      void refreshSidebar();
      if (note.id !== noteId) return; // it was left: the answer is in the note
      updated ??= await call('get_note', { id: noteId }); // a failed turn has kept the post
      if (updated) applySaved(updated);
      await paintView();
      paintModeline();
      if (stage.current || mode !== 'view') return;
      viewEl.scrollTop = viewEl.scrollHeight;
      if (!failure) activeChatComposer?.focus();
    });
  }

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
  function setLanguage() {
    if (view) view.dispatch({ effects: language.reconfigure(languageFor(note.content_type)) });
  }
  function setEditable(on) {
    if (view) view.dispatch({ effects: editable.reconfigure(EditorView.editable.of(on)) });
  }

  async function insertClipboardImage(targetView, file = null) {
    if (!targetView || mode !== 'edit' || vimMode !== 'insert') return;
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

  function makeEditor() {
    const blockNonInsert = (e) => {
      if (mode !== 'edit' || vimMode !== 'insert') {
        e.preventDefault();
        return true;
      }
      return false;
    };
    const onPaste = (e, targetView) => {
      if (blockNonInsert(e)) return true;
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
        Prec.highest(keymap.of([{ key: 'Tab', run: acceptCompletion }])), // Tab takes the highlighted completion, if there is a list
        vim(),
        editable.of(EditorView.editable.of(mode === 'edit')),
        language.of(languageFor(note.content_type)),
        Prec.highest(
          EditorView.domEventHandlers({
            beforeinput: blockNonInsert,
            compositionstart: blockNonInsert,
            paste: onPaste,
            drop: blockNonInsert,
          }),
        ),
        keymap.of(
          INLINE_FORMATS.filter((f) => f.key).map((f) => ({
            key: f.key,
            run: () => {
              applyFormat(f);
              return true;
            },
          })),
        ),
        setup.of(basicSetup),
        pathCompletion((typed) => call('complete_path', { typed })),
        thumbnailPreviews('editor', call),
        EditorView.lineWrapping,
        EditorView.updateListener.of((u) => {
          if (u.docChanged || u.selectionSet) paintModeline();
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

  function enterEdit(focusTitle = false) {
    if (note.lock === 'locked') return void viewEl.querySelector('.note-locked input')?.focus();
    if (turnHere()) return setMessage('This chat is being answered. Stop it to edit it.');
    if (mode === 'edit') return;
    mode = 'edit';
    noteHeader.closeMenu();
    setMessage('');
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
    paintModeline();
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

  async function exitEdit() {
    if (!(await save())) return; // stay in the editor if it could not be saved
    setCalendarState(note.id, null);
    await showInView({ sidebar: false }); // saving has already refreshed the list
  }

  // ---- notes locked with a password ----------------------------------------
  // Opened one by one, and locked again by hand, after a while with nothing done, or with the vault.
  const IDLE = 10 * 60 * 1000;
  const openIds = new Set();
  let lastUsed = Date.now();
  const onUse = () => {
    lastUsed = Date.now();
  };
  const USES = ['keydown', 'pointerdown', 'wheel'];
  for (const name of USES) document.addEventListener(name, onUse, { capture: true, passive: true });
  const idleTimer = setInterval(() => {
    if (openIds.size && Date.now() - lastUsed > IDLE) {
      onUse(); // asked for once
      enqueue(lockAll);
    }
  }, 15000);

  let drawing = Promise.resolve();
  /** Keep the drawn page of an open note with it, for exports. Not waited for by a save; locking waits for it. */
  function draw(id) {
    drawing = drawing
      .then(() => keepDrawn(call, id))
      .catch((e) => {
        console.error('a locked note could not be drawn', e); // its export says it has not been
      });
    return drawing;
  }

  /** Show the note again as the vault now has it, with nothing of what it was left in the page. */
  async function showLock(n) {
    if (n.lock === 'open') openIds.add(n.id);
    else openIds.delete(n.id);
    paintTicket++;
    bodyEl.replaceChildren();
    putOnPage(n, { saved: true });
    await showInView();
  }

  async function openLocked(password) {
    const n = await call('lock_open', { noteId: note.id, password });
    if (n.id !== note.id) return void openIds.add(n.id); // another note was gone to meanwhile
    await showLock(n);
    draw(n.id);
  }

  /** `:lock-now`: lock the note on the page again. */
  async function lockNow() {
    if (note.lock !== 'open') return setMessage('This note is not an unlocked one.');
    if (!(await save())) return;
    await drawing;
    await call('lock_close', { noteId: note.id });
    await showLock(await call('get_note', { id: note.id }));
  }

  async function lockAll() {
    if (note.lock === 'open' && !(await save())) return; // it cannot be saved: what was written is not thrown away
    await drawing;
    await call('lock_close', { noteId: null });
    openIds.clear();
    if (dialogEl.open) dialogEl.close();
    if (note.lock === 'open') {
      await showLock(await call('get_note', { id: note.id }));
      setMessage('Locked: nothing was done for a while.');
    }
  }

  /** `:lock-note`, File ▸ Lock Note: lock it with a new password, or an unlocked one again. */
  async function lockNote() {
    if (dialogEl.open) return;
    if (note.lock === 'open') return lockNow();
    if (note.lock === 'locked') return setMessage('This note is locked.');
    syncFromEditor();
    if (!(await save())) return;
    if (!everSaved) return setMessage('There is nothing to lock.');
    const { id } = note;
    const made = await askLock(dialogEl, note.title, ({ password }) => call('lock_note', { noteId: id, base: base.revision, password }));
    if (!made) return;
    await showLock(made.done);
    await draw(id);
    void refreshSidebar();
    setMessage('Locked. It is open until you lock it, or for ten minutes with nothing done.');
  }

  async function changeNotePassword() {
    if (dialogEl.open) return;
    if (!note.lock) return setMessage('This note has no password.');
    if (note.lock === 'open' && !(await save())) return;
    await drawing;
    const { id } = note;
    const made = await askChange(dialogEl, note.title, ({ password, newPassword }) => call('lock_change', { noteId: id, password, newPassword }));
    if (!made) return;
    await showLock(made.done);
    setMessage('The password was changed.');
  }

  /** What the menu in the note's header offers, as the note is now. */
  function noteMenuItems() {
    if (note.lock) {
      return [
        ['Change Password…', 'password', () => enqueue(changeNotePassword)],
        ['Remove Lock…', 'lock-open', () => enqueue(removeLock)],
      ];
    }
    const lockable = everSaved && !note.media && LOCKABLE.includes(note.content_type) && !note.title.startsWith('@:/');
    return lockable ? [['Encrypt Note…', 'lock', () => enqueue(lockNote)]] : [];
  }

  async function removeLock() {
    if (dialogEl.open) return;
    if (!note.lock) return setMessage('This note is not locked.');
    if (note.lock === 'open' && !(await save())) return;
    await drawing;
    const { id } = note;
    const made = await askRemove(dialogEl, note.title, ({ password }) => call('lock_remove', { noteId: id, password }));
    if (!made) return;
    await showLock(made.done);
    setMessage('The lock was taken off.');
  }

  // ---- commands: :w, :saveas, :lock ---------------------------------------
  const dialogEl = el('dialog');
  root.append(dialogEl);

  function openSaveAs() {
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
      try {
        await call('save_scratch', { path: chosen, passphrase: pass.value });
        scratch = false;
        vaultPath = chosen;
        dialogEl.close();
        paintModeline();
      } catch (ex) {
        err.textContent = String(ex);
      }
    });
    dialogEl.replaceChildren(form);
    dialogEl.showModal();
  }

  async function lockVault() {
    if (scratch) {
      const form = el('form', '', { method: 'dialog' });
      const discard = el('button', 'Discard', { type: 'submit' });
      const cancel = el('button', 'Cancel', { type: 'button' });
      cancel.addEventListener('click', () => dialogEl.close());
      form.append(
        el('p', 'This scratch vault exists only in memory and will be lost. Use :saveas first to keep it.'),
        discard,
        ' ',
        cancel,
      );
      form.addEventListener('submit', async (e) => {
        e.preventDefault();
        dialogEl.close();
        const closed = await invoke('lock');
        onLock(closed?.warning ?? '');
      });
      dialogEl.replaceChildren(form);
      dialogEl.showModal();
      return;
    }
    if (!(await save())) return;
    await drawing;
    const closed = await invoke('lock');
    onLock(closed?.warning ?? '');
  }

  /** A modal question. Resolves true only for the button that does the thing; Esc and Cancel say no,
   *  and Cancel is the button that has the focus, so a stray Enter does nothing. */
  function confirmDialog(heading, text, label) {
    return new Promise((resolve) => {
      const form = el('form', '', { method: 'dialog' });
      const yes = el('button', label, { type: 'submit' });
      const no = el('button', 'Cancel', { type: 'button' });
      let settled = false;
      // answer from the buttons themselves; the dialog's own close event (Esc) is the fallback
      const finish = (answer) => {
        if (settled) return;
        settled = true;
        resolve(answer);
        if (dialogEl.open) dialogEl.close();
      };
      form.append(el('h2', heading), el('p', text), yes, ' ', no);
      form.addEventListener('submit', (e) => {
        e.preventDefault();
        finish(true);
      });
      no.addEventListener('click', () => finish(false));
      dialogEl.addEventListener('close', () => finish(false), { once: true });
      dialogEl.replaceChildren(form);
      dialogEl.showModal();
      no.focus();
    });
  }

  /** What to do about parts of a note changed both here and elsewhere: 'mine', 'copy', or null to leave it unsaved. */
  function conflictDialog(names, mayCopy = true) {
    return new Promise((resolve) => {
      const form = el('form', '', { method: 'dialog' });
      const copy = el('button', 'Keep both', { type: 'button', title: 'Save yours as a note of its own, and keep this one as it is in the vault' });
      const mine = el('button', 'Use mine', { type: 'button', title: 'Save yours over the other change' });
      const no = el('button', 'Cancel', { type: 'button' });
      const finish = (answer) => {
        resolve(answer); // only the first answer counts
        if (dialogEl.open) dialogEl.close();
      };
      copy.addEventListener('click', () => finish('copy'));
      mine.addEventListener('click', () => finish('mine'));
      no.addEventListener('click', () => finish(null));
      copy.hidden = !mayCopy;
      form.append(el('h2', 'This note was changed elsewhere'), el('p', `Both changed: ${names.join(', ')}.`), copy, ' ', mine, ' ', no);
      dialogEl.addEventListener('close', () => finish(null), { once: true });
      dialogEl.replaceChildren(form);
      dialogEl.showModal();
      (mayCopy ? copy : mine).focus();
    });
  }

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
    if (!(await confirmDialog(`Delete ${name}?`, 'It, its tags and its fields will be gone, and this cannot be undone.', 'Delete note'))) return;
    try {
      await call('delete_note', { noteId: note.id });
    } catch (e) {
      return setMessage(String(e));
    }
    await showBlank();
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
    await drawing;
    const name = scratch ? 'Notes' : vaultPath.split(/[\\/]/).pop().split('.')[0] || 'Notes';
    try {
      await showExport(dialogEl, call, name, setMessage);
    } catch (e) {
      setMessage(String(e));
    }
  }

  /** File ▸ Delete Vault: after asking, delete the open vault and return to the start. */
  async function deleteVault() {
    if (dialogEl.open) return;
    const text = scratch
      ? 'This scratch vault exists only in memory. Everything in it will be lost.'
      : `This deletes the file ${vaultPath} and every note in it. It cannot be undone. Backups already made are kept (:backups).`;
    if (!(await confirmDialog('Delete this vault?', text, 'Delete vault'))) return;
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

  /** Make a note loaded from the vault the one on show, in view mode. */
  async function showLoaded(n) {
    if (note.id && note.id !== n.id && note.title && !isReplNote()) lastTitle = note.title;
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

  /** File ▸ New Note: save this note, then start a blank one in the editor, cursor on the title. */
  async function newNote() {
    stage.close();
    if (!(await save())) return;
    putOnPage(blankNote(), { saved: false });
    mode = 'view';
    viewEl.hidden = true;
    enterEdit();
    await refreshSidebar();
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
    if (!fresh) return false;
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
   * the full name, `short` the shortest prefix Vim takes for it (and a name the `:` box knows too). Each command takes
   * the words typed after it.
   */
  const COMMANDS = [
    { name: 'write', short: 'w', run: () => save() },
    { name: 'close', short: 'c', run: () => closeNote() },
    { name: 'saveas', short: 'sav', run: () => openSaveAs() },
    { name: 'lock', short: 'lock', run: () => lockVault() },
    { name: 'lock-note', short: 'lock-note', run: () => lockNote() },
    { name: 'lock-now', short: 'lock-now', run: () => lockNow() },
    { name: 'note-password', short: 'note-password', run: () => changeNotePassword() },
    { name: 'remove-lock', short: 'remove-lock', run: () => removeLock() },
    { name: 'backups', short: 'backups', run: () => openBackups() },
    { name: 'export', short: 'export', run: () => exportHtml() },
    { name: 'restore-initial-notes', short: 'restore-initial-notes', run: () => restoreInitialNotes() },
    { name: 'restore', short: 'restore', run: (args) => restoreInitialNote(args.join(' ')) },
    { name: 'open', short: 'o', run: (args) => openNote(args.join(' ')) },
    { name: 'journal', short: 'journal', run: (args) => openJournal(args[0] || '') },
    { name: 'calendar', short: 'cal', run: (args) => openCalendar(args.join(' ')) },
    { name: 'chat', short: 'chat', run: () => newChat() },
    { name: 'model-setup', short: 'model-setup', run: () => setupModel() },
    { name: 'repl', short: 'repl', run: () => openRepl() },
    { name: 'mcp', short: 'mcp', run: (args) => mcpCommand(args[0] || '') },
  ];

  /** A command line, as typed after `:`: the first word is the command, the rest are its arguments. */
  async function runCommand(text) {
    const [name, ...args] = text.trim().split(/\s+/);
    if (!name) return;
    const command = COMMANDS.find((c) => c.name === name || c.short === name);
    if (!command) return setMessage(`Not an editor command: ${name}`);
    await command.run(args);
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
  let lastGAt = 0;
  function handleVimScroll(e, target) {
    if (e.metaKey || e.altKey) return false;
    if (e.ctrlKey) {
      const k = e.key.toLowerCase();
      if (k === 'd' || k === 'u' || k === 'f' || k === 'b') {
        e.preventDefault();
        const factor = k === 'd' || k === 'u' ? 0.5 : 0.9;
        const dir = k === 'd' || k === 'f' ? 1 : -1;
        target.scrollTop += dir * Math.max(60, Math.round(target.clientHeight * factor));
        lastGAt = 0;
        return true;
      }
      return false;
    }
    if (e.key === 'j') {
      e.preventDefault();
      target.scrollTop += 60;
    } else if (e.key === 'k') {
      e.preventDefault();
      target.scrollTop -= 60;
    } else if (e.key === 'h') {
      e.preventDefault();
      target.scrollLeft -= 60;
    } else if (e.key === 'l') {
      e.preventDefault();
      target.scrollLeft += 60;
    } else if (e.key === 'd') {
      e.preventDefault();
      target.scrollTop += Math.max(60, Math.round(target.clientHeight * 0.5));
    } else if (e.key === 'u') {
      e.preventDefault();
      target.scrollTop -= Math.max(60, Math.round(target.clientHeight * 0.5));
    } else if (e.key === 'G') {
      e.preventDefault();
      target.scrollTop = target.scrollHeight;
    } else if (e.key === 'g') {
      const now = Date.now();
      if (now - lastGAt <= 400) {
        e.preventDefault();
        target.scrollTop = 0;
        lastGAt = 0;
      } else {
        lastGAt = now;
      }
      return true;
    } else {
      lastGAt = 0;
      return false;
    }
    lastGAt = 0;
    return true;
  }

  const onKey = (e) => {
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
    if (mode !== 'view') return;
    if (e.target.closest && e.target.closest('input, textarea, select, dialog, .cm-editor')) return;
    if (handleVimScroll(e, viewEl)) return;
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === 'i') {
      e.preventDefault();
      enterEdit();
    } else if (e.key === ':') {
      e.preventDefault();
      openCmd();
    }
  };
  const onScroll = () => {
    if (mode === 'view' || stage.current) paintModeline();
  };
  const onEscape = (e) => {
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
    if (mode === 'view' && !(isBlank() && !everSaved) && doubleEsc.press()) {
      e.preventDefault();
      e.stopPropagation();
      enqueue(async () => {
        syncFromEditor();
        if (!(await save())) return;
        await showBlank();
        doubleEsc.reset();
      });
    }
  };
  document.addEventListener('keydown', onEscape, true);
  document.addEventListener('keydown', onKey);
  stageEl.addEventListener('scroll', onScroll);
  viewEl.addEventListener('scroll', onScroll); // the note scrolls in its own area, not the page
  // A menu item pressed while a dialog is open is ignored; otherwise it takes its place in the queue.
  const fromMenu = (action) => () => {
    if (!dialogEl.open) enqueue(action);
  };
  // Coqui's events (a script's `(display :toast ...)`): one channel, each topic to what shows it
  const events = createEvents(listen);
  wireDisplay(events, { modelineToast: (text, opts) => paintModeline.toast(text, opts) });
  events.on('chromium', () => sidebar.refreshIf('sidebar.chromium'));
  events.on('vault', (payload) => {
    void refreshSidebar();
    if (payload && payload.noteId) void reloadIfTouched([{ id: payload.noteId }]);
  });
  // The backend's messages this page listens for: what each one does. Every one is taken away again in teardown.
  const LISTENERS = [
    // the menu
    ['new-note', fromMenu(newNote)],
    ['remove-thought-blocks', fromMenu(removeThoughts)],
    ['new-chat', fromMenu(newChat)],
    ['new-repl', fromMenu(openRepl)],
    ['save-note', fromMenu(saveNote)],
    ['save-note-as', fromMenu(async () => saveNoteAs())],
    ['clone', fromMenu(cloneNote)],
    ['lock-note', fromMenu(lockNote)],
    ['note-password', fromMenu(changeNotePassword)],
    ['remove-lock', fromMenu(removeLock)],
    ['edit-note', fromMenu(async () => editNote())],
    ['copy-note', fromMenu(copyNote)],
    ['extract-transclude', fromMenu(async () => !editEl.hidden && extract('transclude'))],
    ['extract-link', fromMenu(async () => !editEl.hidden && extract('link'))],
    // File ▸ Save: a scratch vault asks where to keep it and for a passphrase; a saved vault just saves the note.
    ['save', fromMenu(async () => (scratch ? openSaveAs() : save()))],
    ['export-html', fromMenu(exportHtml)],
    ['delete-note', fromMenu(deleteNote)],
    ['delete-vault', fromMenu(deleteVault)],
    ['paste-image', fromMenu(async () => {
      if (mode === 'edit' && vimMode === 'insert' && view) await insertClipboardImage(view, null);
    })],
    // what goes on in the vault
    ['repl:chat', ({ payload }) => enqueue(() => onReplChat(payload))],
    ['model:changed', () => void paintModelBar()],
    ['chat:updated', ({ payload }) => {
      if (payload && payload.noteId === note.id) void refreshChatFromBackend();
    }],
  ];
  const listening = LISTENERS.map(([name, handler]) => listen(name, handler));
  teardown = () => {
    for (const off of listening) off.then((f) => f());
    events.dispose();
    clearInterval(idleTimer);
    for (const name of USES) document.removeEventListener(name, onUse, { capture: true });
    endChat();
    dropLlmComposer();
    activeReplComposer?.destroy();
    document.removeEventListener('keydown', onEscape, true);
    document.removeEventListener('keydown', onKey);
    document.removeEventListener('click', onExternalLink);
    document.removeEventListener('auxclick', onExternalLink);
    viewEl.removeEventListener('scroll', onScroll);
    stageEl.removeEventListener('scroll', onScroll);
    stage.close();
    if (view) view.destroy();
    teardown = null;
  };

  void call('lock_close', { noteId: null }).catch(() => {}); // a page that starts again has no note open
  paintView().then(paintModeline);
  refreshSidebar();
  void loadSettings();
  if (notice) setMessage(notice);
}
