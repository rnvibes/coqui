import { isBlankDraft } from './draft.js';
import { bindingOf, taskOf } from './bound-value.js';
import { buildAside } from './aside.js';
import { contentTypes, noteType, isMarkupType } from './content-types.js';
import { invoke } from '@tauri-apps/api/core';
import katex from 'katex';
import 'katex/dist/katex.min.css';
import { renderMath } from './math.js';
import { showFullScreenError } from './full-screen-error.js';
import { listen } from '@tauri-apps/api/event';
import { save as saveDialog } from '@tauri-apps/plugin-dialog';
import { EditorView, basicSetup } from 'codemirror';
import { EditorState, Compartment, Prec } from '@codemirror/state';
import { keymap } from '@codemirror/view';
import { vim, Vim, getCM } from '@replit/codemirror-vim';

import { el, icon } from './dom.js';
import { tagsEditor } from './tags.js';
import { addImportButtons } from './import-button.js';
import { addBakeButtons } from './bake-button.js';
import { addLogInputs } from './log-input.js';
import { pathCompletion } from './path-complete.js';
import { acceptCompletion } from '@codemirror/autocomplete';
import { createStage } from './stage.js';
import { openExtract, transcludeOf } from './extract.js';
import { SETTINGS_TITLE, applySettings, isFontSetting, loadFontSettings, loadSettings, refreshThemeIfActive } from './settings.js';
import { DoubleEsc } from './double-esc.js';
import { lineChanges } from './prettify.js';
import { languageFor } from './lang/language.js';
import { INLINE_FORMATS, INLINE_WIDGETS, BLOCK_WIDGETS, applyWidget, formatTitle, toggleInline, widgetTitle } from './inline-format.js';
import { buildChatComposer } from './chat-composer.js';
import { buildReplComposer } from './repl-composer.js';
import { removeThoughtBlocks } from './thoughts.js';
import { setCalendarState, wireCalendars } from './calendar.js';
import { createSidebar } from './sidebar.js';
import { createModeline } from './modeline.js';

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
  const note = { id: crypto.randomUUID(), title: '', content_type: noteType(), media: false, tags: [], fields: [], content: '' };
  let mode = 'view'; // 'view' or 'edit'
  let vimMode = 'normal';
  let scratch = status.mode === 'scratch';
  let vaultPath = status.path || null; // where the open vault is saved, once it is
  let everSaved = false;
  let promise = null; // the title of a note started from a missing link, until it is saved
  let prefab = null; // a day's journal as it was made ({ title, content, tags }), until something is written in it
  let view = null;
  const doubleEsc = new DoubleEsc();
  const doubleAlt = new DoubleEsc(); // the same quick double press, for Alt

  // ---- elements -----------------------------------------------------------
  const viewEl = el('div', '', { id: 'note-view' });
  const editEl = el('div', '', { id: 'note-edit', hidden: true });
  const stageEl = el('div', '', { id: 'stage-view', hidden: true }); // a file being looked at, in place of the note
  const message = el('p', '', { role: 'alert' });
  const modeline = el('div', '', { id: 'modeline' });
  const cmdForm = el('form', '', { hidden: true });
  const cmdInput = el('input', '', { type: 'text', autocomplete: 'off' });
  cmdForm.append(':', cmdInput);

  const titleInput = el('input', '', { type: 'text', name: 'title', autocomplete: 'off', placeholder: 'Untitled: saved as Note' });
  const titleLabel = el('label', 'Title: ');
  titleLabel.append(titleInput);

  const typeSelect = el('select', '', { name: 'content_type' });
  for (const [value, label] of contentTypes()) typeSelect.append(el('option', `${label} [${value}]`, { value }));
  const typeLabel = el('label', 'Type: ');
  typeLabel.append(typeSelect);

  const tags = tagsEditor(() => note.tags, () => paintModeline());

  const toolbar = el('div', '', { className: 'note-edit-toolbar' });
  const editorHost = el('div');
  const fieldsEl = el('div', '', { className: 'fields-grid' });
  const mediaEl = el('div', '', { className: 'media-preview' }); // the picture of an image note, above its fields
  editEl.append(titleLabel, typeLabel, tags.el, toolbar, editorHost, mediaEl, fieldsEl);
  const { aside, pages } = buildAside(
    (entry) => enqueue(() => stage.viewFile(entry)),
    (tab) => {
      if (tab === 'files' && !stage.current) {
        enqueue(async () => {
          if (stage.current) return;
          const last = await call('get_last_viewed_file').catch(() => null);
          if (last && !stage.current) {
            await stage.viewFile({ path: last.path, name: last.name }, { scrollTop: last.scroll_top, chunks: last.chunks });
          }
        });
      }
    },
  );
  // the Notes page holds one box, `.notes-list-aside`, around the whole list
  const noteList = el('ul');
  pages.notes.append(el('div', '', { className: 'notes-list-aside' }));
  pages.notes.firstChild.append(noteList);
  root.append(aside, viewEl, editEl, stageEl, cmdForm, message, modeline);

  // The sidebar's right border is its handle: take the edge and drag it, and the
  // grid follows. The 4px slack makes the thin border easy to catch.
  const nearEdge = (e) => Math.abs(e.clientX - aside.getBoundingClientRect().right) <= 4;
  const hintEdge = (e) => {
    root.style.cursor = nearEdge(e) ? 'col-resize' : '';
  };
  const startResize = (e) => {
    if (e.button !== 0 || !nearEdge(e)) return;
    e.preventDefault();
    const startX = e.clientX;
    const startWidth = aside.getBoundingClientRect().width;
    const move = (ev) => {
      root.style.gridTemplateColumns = `${Math.max(0, startWidth + ev.clientX - startX)}px minmax(0, 1fr)`;
    };
    const up = () => {
      document.removeEventListener('mousemove', move);
      document.removeEventListener('mouseup', up);
    };
    document.addEventListener('mousemove', move);
    document.addEventListener('mouseup', up);
  };
  root.addEventListener('mousemove', hintEdge);
  root.addEventListener('mousedown', startResize);

  const sidebar = createSidebar({
    aside,
    noteList,
    getCurrentId: () => note.id,
    call,
    setMessage: (text) => setMessage(text),
    onOpen: (id) => enqueue(() => openById(id)),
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

  /** A note that holds a setting was saved (from its editor, or by a control on another note's page): apply it now. */
  function appliedSetting(saved) {
    if (saved.title === SETTINGS_TITLE) applySettings(saved.fields);
    if (isFontSetting(saved)) void loadFontSettings();
    refreshThemeIfActive(saved);
  }

  /** This note was changed in the vault under us: take the saved version. */
  function applySaved(saved) {
    note.title = saved.title;
    note.content = saved.content;
    note.content_type = saved.content_type;
    note.media = Boolean(saved.media);
    note.tags = saved.tags;
    note.fields = saved.fields.map(fieldShape);
    everSaved = true;
    promise = null;
    titleInput.value = note.title;
    appliedSetting(saved);
    if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: note.content } });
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

  viewEl.addEventListener('change', (e) => {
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
    enqueue(() => applyChange({ task, bound, done, control }));
  });

  async function applyChange({ task, bound, done, control }) {
    if ((task || bound).noteId === note.id) {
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
    await paintView();
    paintModeline();
    void refreshSidebar();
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
    getState: () => ({ note, mode, vimMode, scratch, view, stage, stageEl, viewEl }),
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

  function paintFields() {
    fieldsEl.replaceChildren();
    note.fields.forEach((f, index) => {
      const input = el('input', '', { type: 'text', value: f.text, className: 'field-value', autocomplete: 'off' });
      input.addEventListener('input', () => {
        f.text = input.value;
      });
      const label = el('span', `${f.name}:`, { className: 'field-name' });
      const remove = el('button', 'Remove field', { type: 'button' });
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

    const nameIn = el('input', '', { type: 'text', placeholder: 'field name', autocomplete: 'off' });
    const valueIn = el('input', '', { type: 'text', placeholder: 'field value', className: 'field-value', autocomplete: 'off' });
    const add = el('button', '+ ADD', { type: 'button' });
    const doAdd = () => {
      const name = nameIn.value.trim();
      if (!name) return;
      const existing = note.fields.find((f) => f.name === name);
      if (existing) existing.text = valueIn.value;
      else note.fields.push({ name, text: valueIn.value });
      paintFields();
      fieldsEl.querySelector('input[placeholder="field name"]').focus();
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
    const addRow = el('div', '', { className: 'field-add' });
    addRow.append('Add a new field: ', nameIn, ' ', valueIn, ' ', add);
    fieldsEl.append(addRow);
  }

  // ---- toolbar ------------------------------------------------------------
  function applyFormat(fmt) {
    if (!view) return;
    const { from, to } = view.state.selection.main;
    const change = toggleInline(view.state.doc.toString(), from, to, fmt);
    view.dispatch({ changes: change.changes, selection: change.selection });
    view.focus();
  }
  for (const fmt of INLINE_FORMATS) {
    const b = el('button', '', { type: 'button', title: formatTitle(fmt) });
    b.setAttribute('aria-label', fmt.title);
    b.append(el('i', '', { className: `ph ${fmt.icon}` }));
    b.addEventListener('mousedown', (e) => e.preventDefault()); // keep the editor's selection
    b.addEventListener('click', () => applyFormat(fmt));
    toolbar.append(b, ' ');
  }
  toolbar.append(el('span', '', { className: 'toolbar-sep' }), ' ');
  for (const fmt of INLINE_WIDGETS) {
    const b = el('button', '', { type: 'button', title: formatTitle(fmt) });
    b.setAttribute('aria-label', fmt.title);
    b.append(el('i', '', { className: `ph ${fmt.icon}` }));
    b.addEventListener('mousedown', (e) => e.preventDefault()); // keep the editor's selection
    b.addEventListener('click', () => applyFormat(fmt));
    toolbar.append(b, ' ');
  }
  for (const w of BLOCK_WIDGETS) {
    const b = el('button', '', { type: 'button', title: widgetTitle(w) });
    b.setAttribute('aria-label', w.title);
    b.append(el('i', '', { className: `ph ${w.icon}` }));
    b.addEventListener('mousedown', (e) => e.preventDefault()); // keep the editor's selection
    b.addEventListener('click', () => {
      if (!view) return;
      const { from, to } = view.state.selection.main;
      const change = applyWidget(view.state.doc.toString(), from, to, w);
      view.dispatch({ changes: change.changes, selection: change.selection });
      view.focus();
    });
    toolbar.append(b, ' ');
  }

  // Extract: the selection becomes a note of its own (in a modal, tagged with this note), and is replaced here
  // by a transclusion of it. Only the new note is saved; this one is saved as it always is.
  async function extract(kind = 'transclude') {
    if (!view || dialogEl.open) return;
    const { from, to } = view.state.selection.main;
    const text = view.state.sliceDoc(from, to);
    if (!text.trim()) return setMessage('Select some text to extract.');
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
  const extractButton = el('button', 'Extract', { type: 'button', title: 'Move the selected text into a new note, and transclude it here' });
  extractButton.addEventListener('mousedown', (e) => e.preventDefault()); // keep the editor's selection
  extractButton.addEventListener('click', () => enqueue(extract));
  toolbar.append(extractButton);

  // ---- saving -------------------------------------------------------------
  function syncFromEditor() {
    if (view) note.content = view.state.doc.toString();
  }

  function isBlank() {
    // a day's journal nobody has written in is not worth a row either
    const untouched = prefab && note.title === prefab.title && note.content === prefab.content && JSON.stringify(note.tags) === JSON.stringify(prefab.tags) && note.fields.length === 0;
    return untouched || isBlankDraft(note, promise);
  }

  /** Save the note; a blank note that was never saved is not worth a row. */
  async function save() {
    syncFromEditor();
    if (!everSaved && isBlank()) return true; // nothing was written: there is nothing to keep
    // a REPL note that is only being viewed has nothing of the page's to save: its log is written by the backend, and a
    // chat may have added to it since the page last read it, which saving what the page holds would undo
    if (everSaved && mode === 'view' && note.content_type === 'vnd.note-repl') return true;
    try {
      const saved = await call('save_note', {
        note: { id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: note.tags, fields: note.fields },
      });
      everSaved = true;
      promise = null;
      prefab = null;
      setMessage('');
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
        if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: note.content } });
      }
      return true;
    } catch (e) {
      setMessage(String(e));
      return false;
    }
  }

  /** Make the note on screen a blank one: a new id, no title, nothing in it, and nothing saved behind it. */
  function loadBlank() {
    note.id = crypto.randomUUID();
    note.title = '';
    note.content_type = noteType();
    note.media = false;
    note.content = '';
    note.tags = [];
    note.fields = [];
    if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: '' }, selection: { anchor: 0 } });
    titleInput.value = '';
  }

  // ---- view and edit ------------------------------------------------------
  /** What a drawn page needs once it is in the document. */
  function decorate(target) {
    renderMath(target, katex.render);
    addImportButtons(target, (noteId, at) => enqueue(() => importImage(noteId, at)));
    addBakeButtons(target, (noteId, at) => enqueue(() => bakeScript(noteId, at)));
    addLogInputs(target, (noteId, text) => enqueue(() => logEntry(noteId, text)));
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

  /** Enter in the box of an event log: the backend files the text under the current minute; this page follows. */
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
    if (changed.id === note.id) {
      note.content = changed.content;
      if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: note.content } });
    }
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
    if (changed.id === note.id) {
      note.content = changed.content;
      if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: note.content } });
    }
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

  let paintTicket = 0;
  async function paintView() {
    const ticket = ++paintTicket;
    try {
      const html = await call('render', { content: note.content, contentType: note.content_type, noteId: note.id });
      if (ticket !== paintTicket) return; // a newer paint has started; this answer is old
      viewEl.innerHTML = html;
      decorate(viewEl);
    } catch (e) {
      if (ticket !== paintTicket) return;
      viewEl.textContent = '';
      setMessage(String(e));
    }
    paintLlmComposer();
    paintReplComposer();
    if (mode === 'view' && !viewEl.hidden && !stage.current) {
      const active = document.activeElement;
      const inAppInput = active && active !== document.body && !viewEl.contains(active) && !active.closest('aside');
      if (!inAppInput) viewEl.querySelector('input[data-log-note][data-log-focus]')?.focus();
    }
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
    viewEl.querySelector('.repl-composer')?.remove();
    const isRepl = mode === 'view' && !stage.current && isReplNote();
    viewEl.classList.toggle('repl-note', isRepl);
    if (!isRepl) return;
    if (!replHistory.has(note.id)) replHistory.set(note.id, []);
    activeReplComposer = buildReplComposer({
      getPrompt: () => call('repl_prompt', { id: note.id, lastNote: lastTitle }),
      history: replHistory.get(note.id),
      onSubmit: (text) => enqueue(() => runRepl(text)),
    });
    viewEl.append(activeReplComposer.el);
    showChatNotice(); // a chat still going on is said again when the page is drawn again
  }

  // The chat this REPL started last, while it goes on: its notice stays above the prompt, follows what the model is doing,
  // and goes when the chat answers, which the backend has by then added to the log (see chat_jobs.rs).
  let replChat = null; // { handle, title, replNoteId, status, pieces, startedAt }
  let replChatTimer = null;
  const CHAT_WORDS = { queued: 'waiting for the model', thinking: 'thinking…', responding: 'answering…' };
  /** The chat is over (or there is none): stop counting seconds. */
  function endChat() {
    replChat = null;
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
    activeReplComposer.notice(`chat "${replChat.title}"${which}: ${CHAT_WORDS[replChat.status] || replChat.status}${pieces} (${seconds} s)`, { stay: true });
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
    if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } });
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

  /** Copy the note as a new note of its own, under `title`, and show it. */
  async function cloneTo(title) {
    syncFromEditor();
    if (!(await save())) return false;
    let id;
    try {
      id = await call('clone_note_command', { id: note.id, title });
    } catch (e) {
      setMessage(String(e));
      return false;
    }
    await showLoaded(await call('get_note', { id }));
    void refreshSidebar();
    return true;
  }

  /** File ▸ Clone: a copy under the next free title, `Title/1`, `Title/2`... */
  async function cloneNote() {
    if (!note.title) return setMessage('Save the note under a title before cloning it.');
    const base = note.title;
    for (let n = 1; n < 100; n++) {
      const before = note.id;
      if (await cloneTo(`${base}/${n}`)) return setMessage(`Cloned ${base}.`);
      if (note.id !== before || !/already exists/.test(message.textContent)) return;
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

  function paintLlmComposer() {
    if (activeChatComposer) {
      activeChatComposer.destroy();
      activeChatComposer = null;
    }
    viewEl.querySelector('.llm-composer')?.remove();
    const isChat = mode === 'view' && !stage.current && isLlmNote();
    viewEl.classList.toggle('llm-chat', isChat);
    if (!isChat) return;
    activeChatComposer = buildChatComposer({
      call,
      getMediaNoteUrl: (title) => {
        const hit = notes.find((n) => n.media && n.title === title);
        return hit ? `media://localhost/note/${encodeURIComponent(hit.id)}` : null;
      },
      getContextWindow: () => {
        const f = note.fields?.find((x) => x.name === 'context-window');
        const n = f ? Number.parseInt(f.text, 10) : NaN;
        return Number.isFinite(n) && n > 0 ? n : null;
      },
      onSubmit: (text) => enqueue(() => sendLlmMessage(text)),
      onRefreshSidebar: () => refreshSidebar(),
      setMessage,
    });
    viewEl.append(activeChatComposer.el);
  }

  // A turn the page itself sends streams into the page; one started from a REPL writes what the model has given so far into
  // the chat note, and tells the page (`chat:updated`) to read it again, keeping the box where you are typing.
  let llmSending = false;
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
        if (llmSending || !isLlmNote() || mode !== 'view' || stage.current) return;
        const id = note.id;
        const fresh = await call('get_note', { id });
        if (!fresh || llmSending || note.id !== id || mode !== 'view') return;
        const composer = viewEl.querySelector('.llm-composer');
        const atEnd = viewEl.scrollHeight - viewEl.scrollTop - viewEl.clientHeight < 120;
        applySaved(fresh);
        const html = await call('render', { content: note.content, contentType: note.content_type, noteId: note.id });
        if (llmSending || note.id !== id) return;
        viewEl.innerHTML = html;
        decorate(viewEl);
        if (composer) viewEl.append(composer); // the same box, so what is typed in it stays
        if (atEnd) viewEl.scrollTop = viewEl.scrollHeight;
      } while (chatRefresh.again);
    } catch (e) {
      setMessage(String(e));
    } finally {
      chatRefresh = null;
    }
  }

  async function sendLlmMessage(text) {
    syncFromEditor();
    if (!(await save())) return;
    const targetId = note.id;
    const composer = viewEl.querySelector('.llm-composer');
    const userPreview = el('div', '', { className: 'llm-user-preview' });
    const streamBox = el('div', '', { className: 'llm-streaming' });
    if (composer) {
      viewEl.insertBefore(userPreview, composer);
      viewEl.insertBefore(streamBox, composer);
    } else {
      viewEl.append(userPreview, streamBox);
    }
    const quoted = text
      .trim()
      .split('\n')
      .map((l) => (l.trim() ? `> ${l}` : '>'))
      .join('\n');
    try {
      userPreview.innerHTML = await call('render', { content: quoted, contentType: 'text/vnd.coqui', noteId: targetId });
      decorate(userPreview);
    } catch {
      userPreview.textContent = quoted;
    }
    viewEl.scrollTop = viewEl.scrollHeight;

    let thoughtEl = null;
    let bodyEl = null;
    let streamedThought = '';
    let streamedMd = '';
    let renderedThoughtLen = 0;
    let renderedMdLen = 0;
    let renderTimer = null;
    let rendering = false;
    let needsRender = false;
    let active = true;
    llmSending = true;

    async function flushStreamRender() {
      if (!active || rendering) {
        needsRender = true;
        return;
      }
      rendering = true;
      needsRender = false;
      try {
        if (streamedThought.length !== renderedThoughtLen) {
          const snap = streamedThought;
          const html = await call('render_chat_markdown', { content: snap });
          if (!active) return;
          renderedThoughtLen = snap.length;
          if (!thoughtEl) {
            thoughtEl = document.createElement('thought');
            streamBox.prepend(thoughtEl);
          }
          thoughtEl.innerHTML = html;
          decorate(thoughtEl);
        }
        if (streamedMd.length !== renderedMdLen) {
          const snap = streamedMd;
          const html = await call('render_chat_markdown', { content: snap });
          if (!active) return;
          renderedMdLen = snap.length;
          if (!bodyEl) {
            bodyEl = el('div', '', { className: 'llm-stream-body' });
            streamBox.append(bodyEl);
          }
          bodyEl.innerHTML = html;
          decorate(bodyEl);
        }
        viewEl.scrollTop = viewEl.scrollHeight;
      } catch {
        // ignore transient render failure while streaming
      } finally {
        rendering = false;
        if (active && (needsRender || streamedThought.length !== renderedThoughtLen || streamedMd.length !== renderedMdLen)) {
          void flushStreamRender();
        }
      }
    }

    const unlisten = await listen('llm:stream', ({ payload }) => {
      if (!active || !payload || payload.noteId !== targetId) return;
      if (payload.kind === 'thought') {
        streamedThought += payload.text;
      } else if (payload.kind === 'delta') {
        streamedMd += payload.text;
      } else {
        return;
      }
      if (!renderTimer) {
        renderTimer = setTimeout(() => {
          renderTimer = null;
          void flushStreamRender();
        }, 60);
      }
    });

    const unlistenApproval = await listen('llm:tool-approval', ({ payload }) => {
      if (!active || !payload || payload.noteId !== targetId) return;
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
    });

    let updated;
    try {
      updated = await call('llm_chat', { noteId: targetId, prompt: text });
    } catch (e) {
      active = false;
      llmSending = false;
      if (renderTimer) clearTimeout(renderTimer);
      unlisten();
      unlistenApproval();
      setMessage(String(e));
      await paintView();
      return;
    }
    active = false;
    llmSending = false;
    if (renderTimer) clearTimeout(renderTimer);
    unlisten();
    unlistenApproval();
    if (updated.id === note.id) {
      applySaved(updated);
      if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: note.content } });
    }
    setMessage('');
    await paintView();
    paintModeline();
    void refreshSidebar();
    viewEl.scrollTop = viewEl.scrollHeight;
    activeChatComposer?.focus();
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
        basicSetup,
        pathCompletion((typed) => call('complete_path', { typed })),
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
    if (mode === 'edit') return;
    mode = 'edit';
    setMessage('');
    viewEl.hidden = true;
    editEl.hidden = false;
    titleInput.value = note.title;
    // an image kept in the vault has no text: its title, tags and fields are all there is to edit
    typeLabel.hidden = note.media;
    editorHost.hidden = note.media;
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
    syncFromEditor();
    if (!(await save())) return; // stay in the editor if it could not be saved
    setCalendarState(note.id, null);
    mode = 'view';
    setEditable(false);
    editEl.hidden = true;
    viewEl.hidden = false;
    if (document.activeElement) document.activeElement.blur();
    doubleEsc.reset();
    await paintView();
    paintModeline();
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
        await invoke('lock');
        onLock();
      });
      dialogEl.replaceChildren(form);
      dialogEl.showModal();
      return;
    }
    if (!(await save())) return;
    await invoke('lock');
    onLock();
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

  /** Show a blank note, in view mode, with nothing saved behind it. */
  async function showBlank() {
    prefab = null;
    stage.close();
    everSaved = false;
    promise = null;
    loadBlank();
    mode = 'view';
    setEditable(false);
    editEl.hidden = true;
    viewEl.hidden = false;
    if (document.activeElement) document.activeElement.blur();
    doubleEsc.reset();
    setMessage('');
    await paintView();
    paintModeline();
    await refreshSidebar();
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

  /** File ▸ Delete Vault: after asking, delete the open vault and return to the start. */
  async function deleteVault() {
    if (dialogEl.open) return;
    const text = scratch
      ? 'This scratch vault exists only in memory. Everything in it will be lost.'
      : `This deletes the file ${vaultPath} and every note in it. It cannot be undone, and there is no copy.`;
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
    viewEl.querySelector('.llm-composer textarea')?.focus();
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
    note.id = n.id;
    note.title = n.title;
    note.content_type = n.content_type;
    note.media = false;
    note.content = n.content;
    note.tags = n.tags;
    note.fields = [];
    everSaved = false;
    promise = null;
    prefab = { title: n.title, content: n.content, tags: [...n.tags] };
    if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: note.content }, selection: { anchor: 0 } });
    titleInput.value = note.title;
    mode = 'view';
    setEditable(false);
    editEl.hidden = true;
    viewEl.hidden = false;
    if (document.activeElement) document.activeElement.blur();
    doubleEsc.reset();
    setMessage('');
    await paintView();
    paintModeline();
    await refreshSidebar();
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
    prefab = null;
    stage.close();
    note.id = n.id;
    note.title = n.title;
    note.content_type = n.content_type || noteType();
    note.media = Boolean(n.media);
    note.content = n.content;
    note.tags = n.tags;
    note.fields = n.fields.map(fieldShape);
    everSaved = true;
    promise = null;
    mode = 'view';
    if (view) {
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: note.content }, selection: { anchor: 0 } });
    }
    titleInput.value = note.title;
    editEl.hidden = true;
    viewEl.hidden = false;
    if (document.activeElement) document.activeElement.blur();
    doubleEsc.reset();
    setMessage('');
    await paintView();
    paintModeline();
    await refreshSidebar();
  }

  /** Start the note a missing link promises: a blank draft with that title, in the editor. */
  async function promiseNote(title) {
    prefab = null;
    stage.close();
    syncFromEditor();
    if (!(await save())) return;
    note.id = crypto.randomUUID();
    note.title = title;
    note.content_type = noteType();
    note.media = false;
    note.content = '';
    note.tags = [];
    note.fields = [];
    everSaved = false;
    promise = title;
    if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: '' }, selection: { anchor: 0 } });
    mode = 'view';
    enterEdit();
  }

  /** File ▸ New Note: save this note, then start a blank one in the editor, cursor on the title. */
  async function newNote() {
    prefab = null;
    stage.close();
    syncFromEditor();
    if (!(await save())) return;
    note.id = crypto.randomUUID();
    note.title = '';
    note.content_type = noteType();
    note.media = false;
    note.content = '';
    note.tags = [];
    note.fields = [];
    everSaved = false;
    promise = null;
    if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: '' }, selection: { anchor: 0 } });
    mode = 'view';
    viewEl.hidden = true;
    enterEdit(true);
    await refreshSidebar();
  }

  // `:mcp` shows whether the read-only MCP server is on, with the address and token a client needs;
  // `:mcp on` and `:mcp off` switch it. Only notes whose `coqui:permissions` lists `mcp` (and `index`, to be searched) are shared.
  async function mcpCommand(arg) {
    if (arg && arg !== 'on' && arg !== 'off') {
      setMessage('Usage: :mcp [on|off]');
      return;
    }
    const s = await invoke(arg === 'on' ? 'mcp_enable' : arg === 'off' ? 'mcp_disable' : 'mcp_status');
    setMessage(s.enabled ? `MCP on: ${s.url} token ${s.token}` : 'MCP off (:mcp on starts it)');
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

  /** Run a command with the arguments it was given. Each command takes what it needs and ignores the rest. */
  async function runCommandWith(name, args = []) {
    if (name === 'w' || name === 'write') {
      await save();
    } else if (name === 'c' || name === 'close') await closeNote();
    else if (name === 'saveas' || name === 'sav') openSaveAs();
    else if (name === 'lock') await lockVault();
    else if (name === 'restore-initial-notes') await restoreInitialNotes();
    else if (name === 'o' || name === 'open') await openNote(args.join(' '));
    else if (name === 'journal') await openJournal(args[0] || '');
    else if (name === 'calendar' || name === 'cal') await openCalendar(args.join(' '));
    else if (name === 'chat') await openChat();
    else if (name === 'repl') await openRepl();
    else if (name === 'mcp') await mcpCommand(args[0] || '');
    else if (name) setMessage(`Not an editor command: ${name}`);
  }

  /** A command line, as typed after `:`: the first word is the command, the rest are its arguments. */
  async function runCommand(text) {
    const [name, ...args] = text.trim().split(/\s+/);
    await runCommandWith(name, args);
  }

  Vim.defineEx('write', 'w', () => enqueue(() => runCommand('w')));
  Vim.defineEx('saveas', 'sav', () => enqueue(() => runCommand('saveas')));
  Vim.defineEx('lock', 'lock', () => enqueue(() => runCommand('lock')));
  Vim.defineEx('open', 'o', (cm, params) => enqueue(() => runCommand(`open ${params.argString || ''}`)));
  Vim.defineEx('mcp', 'mcp', (cm, params) => enqueue(() => runCommand(`mcp ${params.argString || ''}`)));
  Vim.defineEx('close', 'c', () => enqueue(() => runCommand('close')));
  Vim.defineEx('journal', 'journal', (cm, params) => enqueue(() => runCommand(`journal ${params.argString || ''}`)));
  Vim.defineEx('calendar', 'cal', (cm, params) => enqueue(() => runCommand(`calendar ${params.argString || ''}`)));
  Vim.defineEx('chat', 'chat', () => enqueue(() => runCommand('chat')));
  Vim.defineEx('repl', 'repl', () => enqueue(() => runCommand('repl')));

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
    if (dialogEl.open || !cmdForm.hidden || stage.current) return;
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
  const unlistenNew = listen('new-note', fromMenu(newNote));
  const unlistenReplChat = listen('repl:chat', ({ payload }) => enqueue(() => onReplChat(payload)));
  const unlistenThoughts = listen('remove-thought-blocks', fromMenu(removeThoughts));
  const menuItems = [
    ['new-chat', openChat],
    ['new-repl', openRepl],
    ['save-note', saveNote],
    ['save-note-as', async () => saveNoteAs()],
    ['clone', cloneNote],
    ['edit-note', async () => editNote()],
    ['copy-note', copyNote],
    ['extract-transclude', async () => !editEl.hidden && extract('transclude')],
    ['extract-link', async () => !editEl.hidden && extract('link')],
  ].map(([name, action]) => listen(name, fromMenu(action)));
  const unlistenChatUpdated = listen('chat:updated', ({ payload }) => {
    if (payload && payload.noteId === note.id) void refreshChatFromBackend();
  });
  // File ▸ Save: a scratch vault asks where to keep it and for a passphrase; a saved vault just saves the note.
  const unlistenSave = listen(
    'save',
    fromMenu(async () => {
      syncFromEditor();
      if (scratch) openSaveAs();
      else await save();
    }),
  );
  const unlistenDeleteNote = listen('delete-note', fromMenu(deleteNote));
  const unlistenDeleteVault = listen('delete-vault', fromMenu(deleteVault));
  const unlistenPasteImage = listen(
    'paste-image',
    fromMenu(async () => {
      if (mode === 'edit' && vimMode === 'insert' && view) await insertClipboardImage(view, null);
    }),
  );
  teardown = () => {
    unlistenNew.then((off) => off());
    unlistenReplChat.then((off) => off());
    unlistenThoughts.then((off) => off());
    for (const u of menuItems) u.then((off) => off());
    unlistenChatUpdated.then((off) => off());
    unlistenDeleteNote.then((off) => off());
    unlistenDeleteVault.then((off) => off());
    unlistenPasteImage.then((off) => off());
    unlistenSave.then((off) => off());
    document.removeEventListener('keydown', onEscape, true);
    document.removeEventListener('keydown', onKey);
    viewEl.removeEventListener('scroll', onScroll);
    stage.close();
    root.removeEventListener('mousemove', hintEdge);
    root.removeEventListener('mousedown', startResize);
    root.style.cursor = '';
    if (view) view.destroy();
    teardown = null;
  };

  paintView().then(paintModeline);
  refreshSidebar();
  void loadSettings();
  if (notice) setMessage(notice);
}
