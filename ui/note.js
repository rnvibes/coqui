import { isBlankDraft, SCRATCH_TITLE, TMP_ID } from './draft.js';
import { bindingOf, taskOf } from './bound-value.js';
import { buildAside } from './aside.js';
import { buildPanel } from './panel.js';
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
import { openAnnotate, watchSelection } from './annotate.js';
import { openExtract, transcludeOf } from './extract.js';
import { SETTINGS_TITLE, applySettings, loadSettings, refreshThemeIfActive } from './settings.js';
import { DoubleEsc } from './double-esc.js';
import { lineChanges } from './prettify.js';
import { languageFor } from './lang/language.js';
import { INLINE_FORMATS, INLINE_WIDGETS, BLOCK_WIDGETS, applyWidget, formatTitle, toggleInline, widgetTitle } from './inline-format.js';
import { buildChatComposer } from './chat-composer.js';

let phosphorNames = null;
function hasPhosphorIcon(name) {
  if (!phosphorNames) {
    phosphorNames = new Set();
    for (const sheet of document.styleSheets) {
      let rules;
      try {
        rules = sheet.cssRules;
      } catch {
        continue;
      }
      for (const rule of rules || []) {
        const m = rule.selectorText?.match(/^\.ph\.ph-([a-z0-9-]+)::?before$/);
        if (m) phosphorNames.add(m[1]);
      }
    }
  }
  return phosphorNames.size === 0 || phosphorNames.has(name);
}
import { chatTokenStats, countWords, modelineText, scrollLabel } from './modeline.js';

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

  const note = { id: TMP_ID, title: SCRATCH_TITLE, content_type: noteType(), media: false, tags: [], fields: [], content: '' };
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

  const titleInput = el('input', '', { type: 'text', name: 'title', autocomplete: 'off' });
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
    (entry) => enqueue(() => viewFile(entry)),
    (tab) => {
      if (tab === 'files' && !staged) {
        enqueue(async () => {
          if (staged) return;
          const last = await call('get_last_viewed_file').catch(() => null);
          if (last && !staged) {
            await viewFile({ path: last.path, name: last.name }, { scrollTop: last.scroll_top, chunks: last.chunks });
          }
        });
      }
    },
  );
  // the Notes page holds one box, `.notes-list-aside`, around the whole list
  const noteList = el('ul');
  pages.notes.append(el('div', '', { className: 'notes-list-aside' }));
  pages.notes.firstChild.append(noteList);
  // the note `*self*` is for the prompt: the one on screen, as it is shown (unsaved text and all), and with a file on the
  // stage, which is no note, the empty scratch note `@:/tmp/repl`
  const isScratch = () => note.id === TMP_ID && note.title === SCRATCH_TITLE;
  /** The note the prompt reads as `*self*`. With the scratch note on screen, or a file on the stage, it is none: the backend
   *  holds the scratch note, so what is typed in it is first given to the backend. */
  const focusedNote = async () => {
    if (staged) return null;
    syncFromEditor();
    if (isScratch()) {
      await keepScratch();
      return null;
    }
    return { id: note.id, title: note.title, content: note.media ? '' : note.content, content_type: note.content_type, tags: note.tags, fields: note.fields };
  };
  // the prompt says RANA while `*self*` is the scratch note, and `@Title` while it is a note
  const focusedTitle = () => (staged || note.title.trim() === '' || note.title === SCRATCH_TITLE ? '' : note.title);
  let lastPending = 0; // what the prompt last said was pending, so it says so when that changes
  const panel = buildPanel(async (text) => {
    // the prompt is Steel's: the value it sees, or why it could not
    try {
      const { value, commands, pending, output } = await invoke('rana_eval', { source: text, note: await focusedNote() });
      // the commands it asked for run, in order, once Steel is done
      for (const [name, args] of commands) enqueue(() => runCommandWith(name, args));
      const notes = [];
      if (pending !== lastPending) notes.push(pending ? `${plural(pending, 'write')} pending: w applies them, discard drops them` : '');
      lastPending = pending;
      if (output) await afterOutput();
      return { text: commands.length && value === '#<void>' ? '' : `=> ${value}`, notes: notes.filter(Boolean) };
    } catch (e) {
      return String(e);
    }
  }, () => focusedTitle(), () => {
    if (mode === 'view') void paintPreview();
  });
  root.append(aside, viewEl, editEl, stageEl, cmdForm, message, panel.el, modeline);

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

  // The sidebar lists every note; the one on show is named, the others are links.
  let listTicket = 0;
  const collapsedGroups = new Set();
  const appendNoteIcon = (target, n, fallback) => {
    if (n.icon?.startsWith('icon:')) {
      const name = n.icon.slice(5);
      target.append(hasPhosphorIcon(name) ? el('i', '', { className: `ph ph-${name}` }) : fallback());
    } else if (n.icon) {
      const img = el('img', '', {
        className: 'note-icon',
        src: `media://localhost/note/${encodeURIComponent(n.icon)}`,
        alt: '',
        loading: 'lazy',
      });
      img.addEventListener('error', () => img.replaceWith(fallback()), { once: true });
      target.append(img);
    } else {
      target.append(fallback());
    }
  };
  const renderNoteItem = (n) => {
    const item = el('li');
    appendNoteIcon(item, n, () => el('i', '', { className: `ph ph-${n.media ? 'image' : 'note'}` }));
    item.append(' ');
    if (n.id === note.id) {
      item.append(el('strong', n.label));
    } else {
      const link = el('a', n.label, { href: '#' });
      link.dataset.id = n.id;
      item.append(link);
    }
    return item;
  };
  async function refreshSidebar() {
    const ticket = ++listTicket;
    let notes;
    try {
      notes = await call('list_notes');
    } catch (e) {
      setMessage(String(e)); // with no vault open `call` has already taken over the window
      return;
    }
    if (ticket !== listTicket) return; // a newer refresh has started; this answer is old
    let tree;
    try {
      tree = await call('sidebar_tree');
    } catch (e) {
      setMessage(String(e));
      tree = [{ kind: 'all' }];
    }
    if (ticket !== listTicket) return;

    const poolById = new Map(notes.map((n) => [n.id, n]));
    const mediaByTitle = new Map(notes.filter((n) => n.media && n.title).map((n) => [n.title, n.id]));
    const resolveGroupIcon = (raw) => {
      if (!raw) return null;
      if (raw.startsWith('icon:')) return raw;
      if (mediaByTitle.has(raw)) return mediaByTitle.get(raw);
      return hasPhosphorIcon(raw) ? `icon:${raw}` : null;
    };
    const resolveNode = (node) => {
      if (node.kind === 'all') return { kind: 'all' };
      const children = (node.children || []).map(resolveNode);
      const items = [];
      for (const id of node.note_ids || []) {
        const match = poolById.get(id);
        if (match) {
          poolById.delete(id);
          items.push(match);
        }
      }
      const empty = items.length === 0 && children.every((c) => c.kind === 'group' && c.empty);
      return { kind: 'group', name: node.name, icon: resolveGroupIcon(node.icon), items, children, empty };
    };
    const resolved = (Array.isArray(tree) && tree.length ? tree : [{ kind: 'all' }]).map(resolveNode);
    const remaining = notes.filter((n) => poolById.has(n.id));

    const renderGroupItem = (g, path) => {
      const key = `${path}/${g.name}`;
      const details = el('details', '', { className: g.empty ? 'sidebar-group sidebar-group-empty' : 'sidebar-group' });
      details.open = !collapsedGroups.has(key);
      details.addEventListener('toggle', () => {
        if (details.open) collapsedGroups.delete(key);
        else collapsedGroups.add(key);
      });
      const summary = el('summary');
      appendNoteIcon(summary, { icon: g.icon }, () => document.createTextNode('@'));
      summary.append(g.icon ? ` ${g.name}` : g.name);
      const list = el('ul');
      list.append(...g.items.map(renderNoteItem), ...g.children.map((c) => renderNode(c, key)).flat());
      details.append(summary, list);
      const groupItem = el('li', '', { className: 'sidebar-group-item' });
      groupItem.append(details);
      return groupItem;
    };
    const renderNode = (node, path = '') => {
      if (node.kind === 'all') return remaining.map(renderNoteItem);
      return [renderGroupItem(node, path)];
    };

    noteList.replaceChildren(...resolved.flatMap((n) => renderNode(n)));
  }
  aside.addEventListener('click', (e) => {
    const a = e.target.closest && e.target.closest('a[data-id]');
    if (!a) return;
    e.preventDefault();
    const id = a.dataset.id;
    enqueue(() => openById(id));
  });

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
    if (saved.title === SETTINGS_TITLE) applySettings(saved.fields);
    refreshThemeIfActive(saved);
    if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: note.content } });
  }

  // A task box in the page ticks itself in the text of the note it belongs to, which is saved
  // like any edit. A bound control saves the one property it shows. Then the page is redrawn.
  viewEl.addEventListener('input', (e) => {
    if (e.target.tagName !== 'INPUT' || e.target.type !== 'range') return;
    const readout = e.target.nextElementSibling;
    if (!readout || readout.tagName !== 'SPAN') return;
    const suffix = e.target.dataset.bind?.endsWith('.size') || readout.textContent.endsWith('px') ? 'px' : '';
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
  function setModelineParts(leftText, rightText) {
    modeline.replaceChildren(
      el('span', leftText, { className: 'modeline-left' }),
      el('span', '  ‖  ', { className: 'modeline-sep' }),
      el('span', rightText, { className: 'modeline-right' }),
    );
  }

  function paintModeline() {
    panel.refresh();
    if (staged) {
      setModelineParts(`${staged.entry.name}  ‖  file`, scrollLabel(stageEl.scrollTop, stageEl.scrollHeight, stageEl.clientHeight));
      return;
    }
    let info;
    let docText = note.content;
    if (mode === 'edit' && view) {
      docText = view.state.doc.toString();
      const sel = view.state.selection.main;
      const line = view.state.doc.lineAt(sel.head);
      info = {
        mode: vimMode,
        line: line.number,
        col: sel.head - line.from + 1,
        lines: view.state.doc.lines,
        words: countWords(docText),
      };
    } else {
      info = { mode: 'view', words: countWords(note.content), scroll: scrollLabel(viewEl.scrollTop, viewEl.scrollHeight, viewEl.clientHeight) };
    }
    const chatTokens = note.content_type === 'vnd.note-chat' ? chatTokenStats(docText) : null;
    const t = modelineText({ ...info, title: note.title, tags: note.tags, scratch, chatTokens });
    setModelineParts(t.left, t.right);
  }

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
  async function extract() {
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
        const insert = transcludeOf(title);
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
    if (isScratch()) {
      // the scratch note is held for the session, never kept in the vault: it becomes a note when it is given a title of its own
      try {
        await keepScratch();
      } catch (e) {
        setMessage(String(e));
        return false;
      }
      return true; // there is nothing to save: the scratch note just exists
    }
    // a scratch note that has been given a title is a new note: it has an id of its own, and the scratch note is emptied once it is saved
    const scratchId = note.id === TMP_ID ? note.id : null;
    if (scratchId) note.id = crypto.randomUUID();
    try {
      const saved = await call('save_note', {
        note: { id: note.id, title: note.title, content: note.content, content_type: note.content_type, tags: note.tags, fields: note.fields },
      });
      everSaved = true;
      promise = null;
      prefab = null;
      setMessage('');
      if (scratchId) await call('tmp_clear');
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
      if (scratchId) note.id = scratchId;
      setMessage(String(e));
      return false;
    }
  }

  /** Hand what is typed in the scratch note to the backend, which holds it. */
  const keepScratch = () => call('tmp_set', { note: { id: TMP_ID, title: SCRATCH_TITLE, content: note.content, content_type: note.content_type, tags: [], fields: note.fields.map(({ name, text }) => ({ name, text })) } });

  /** Show the scratch note as the backend holds it. */
  async function loadScratch() {
    const held = await call('tmp_get');
    note.id = TMP_ID;
    note.title = SCRATCH_TITLE;
    note.content_type = held.content_type;
    note.media = false;
    note.content = held.content;
    note.tags = [];
    note.fields = held.fields.map(fieldShape);
    if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: note.content }, selection: { anchor: 0 } });
    titleInput.value = SCRATCH_TITLE;
  }

  // ---- view and edit ------------------------------------------------------
  /** What a drawn page needs once it is in the document. */
  function decorate(target) {
    renderMath(target, katex.render);
    addImportButtons(target, (noteId, at) => enqueue(() => importImage(noteId, at)));
    addBakeButtons(target, (noteId, at) => enqueue(() => bakeScript(noteId, at)));
    addLogInputs(target, (noteId, text) => enqueue(() => logEntry(noteId, text)));
    wireUiWidgets(target);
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
  let staged = null; // { stop: AbortController, session, entry }

  /** Let the stage go: end its reading, show again what was under it. */
  function closeStage() {
    if (!staged) return;
    const { stop, session, entry, chunks } = staged;
    const scrollTop = stageEl.scrollTop;
    staged = null;
    call('set_last_viewed_file', {
      file: { path: entry.path, name: entry.name, scroll_top: scrollTop, chunks: chunks || 0 },
    }).catch(() => {});
    stop.abort();
    if (session !== null) call('view_close', { session }).catch(() => {});
    stageEl.hidden = true;
    stageEl.replaceChildren();
    viewEl.hidden = mode === 'edit';
    editEl.hidden = mode !== 'edit';
    paintModeline();
  }

  function currentStagedSection() {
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
    syncFromEditor();
    if (!(await save())) return;
    let made;
    try {
      const args = /\.(?:pdf|epub)$/i.test(entry.path) ? { path: entry.path, page: currentStagedSection() } : { path: entry.path };
      made = await call('import_file', args);
    } catch (e) {
      return setMessage(String(e));
    }
    await showLoaded(made); // lets the stage go
  }

  /** A file from the Files tab on the stage; the backend says what it is. */
  async function viewFile(entry, restore = null) {
    if (dialogEl.open) return;
    let viewed;
    try {
      viewed = await call('view_file', { path: entry.path });
    } catch (e) {
      return setMessage(String(e));
    }
    if (viewed === null) return; // not a kind of file the viewer opens
    closeStage(); // another file was on it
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

  const lastAnnotatedByPath = new Map();
  const citationByPath = new Map();

  /** Selected text in a viewed file can be kept as a quote in a note: an icon at the end of the selection opens the form. */
  function quoteFrom(sheet, page, entry, signal) {
    watchSelection(page, sheet, {
      signal,
      onPick: async (text, at, released) => {
        let citation = citationByPath.get(entry.path) ?? null;
        if (!citation) {
          try {
            const cite = await call('ensure_citation', { path: entry.path });
            if (cite?.title) {
              citation = { title: cite.title, fields: cite.fields ?? null };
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
        openAnnotate(sheet, {
          text,
          path: entry.path,
          name: entry.name,
          at,
          existing,
          citationTag,
          citationFields: citation?.fields ?? null,
          onSaveCitation: citationTag
            ? async (fields) => {
                const saved = await call('update_citation_fields', { title: citationTag, fields });
                if (citation) citation.fields = saved;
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
    await paintPreview();
    paintLlmComposer();
    if (mode === 'view' && !viewEl.hidden && !staged) {
      const active = document.activeElement;
      const inAppInput = active && active !== document.body && !viewEl.contains(active) && !active.closest('aside');
      if (!inAppInput) viewEl.querySelector('input[data-log-note][data-log-focus]')?.focus();
    }
  }

  const isLlmNote = () => note.content_type === 'vnd.note-chat';
  let activeChatComposer = null;

  function paintLlmComposer() {
    if (activeChatComposer) {
      activeChatComposer.destroy();
      activeChatComposer = null;
    }
    viewEl.querySelector('.llm-composer')?.remove();
    const isChat = mode === 'view' && !staged && isLlmNote();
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
      if (renderTimer) clearTimeout(renderTimer);
      unlisten();
      unlistenApproval();
      setMessage(String(e));
      await paintView();
      return;
    }
    active = false;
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

  /**
   * While the prompt is open, the scratch note is shown at the end of the note on show, fenced, with the button that merges it
   * in. It is drawn here and kept nowhere: it is not part of the note's text, so it cannot be saved, searched or shared.
   */
  async function paintPreview() {
    viewEl.querySelector('.tmp-preview')?.remove();
    if (mode !== 'view' || staged || isScratch() || note.media || !panel.isOpen()) return;
    let held;
    let html;
    try {
      held = await call('tmp_get');
      if (!held.content.trim()) return;
      html = await call('render', { content: held.content, contentType: held.content_type, noteId: null });
    } catch {
      return; // the preview is a convenience: it never gets in the way
    }
    if (mode !== 'view' || staged || isScratch() || !panel.isOpen() || viewEl.querySelector('.tmp-preview')) return;
    const box = el('div', '', { className: 'tmp-preview' });
    const rule = el('div', '', { className: 'repl-rule' });
    const merge = el('button', 'Merge', { type: 'button', title: `Append this to the note and empty ${SCRATCH_TITLE} (or :w)` });
    merge.addEventListener('click', () => enqueue(mergeScratch));
    rule.append(el('span', 'REPL-OUTPUT'), merge);
    const body = el('div');
    body.innerHTML = html;
    box.append(rule, body);
    viewEl.append(box);
  }

  /** The prompt put a value at the end of the scratch note: show it, in the scratch note or under the note on show. */
  async function afterOutput() {
    if (isScratch()) {
      await loadScratch();
      if (mode === 'edit') paintFields();
      else await paintView();
      paintModeline();
    } else {
      await paintPreview();
    }
  }

  const previewShown = () => Boolean(viewEl.querySelector('.tmp-preview'));

  /** The scratch note, appended to the note on show and emptied, in one `:w`. */
  async function mergeScratch() {
    if (isScratch() || staged) {
      report('There is nothing to merge into: open a note first.');
      return;
    }
    if (mode !== 'view') {
      report('Leave the editor (Esc Esc) first.');
      return;
    }
    try {
      await invoke('rana_eval', {
        // the output goes after the note's text as paragraphs of its own, and the divider is not part of it
        source: `(coqui:write (string-append (coqui:read) (if (equal? (coqui:read) "") "" "\\n\\n") (coqui:read :note "${SCRATCH_TITLE}"))) (coqui:clear-note "${SCRATCH_TITLE}")`,
        note: await focusedNote(),
      });
    } catch (e) {
      report(String(e));
      return;
    }
    await applyPending();
  }

  /** The note on screen has been closed: save it, and show the scratch note. */
  async function closeNote() {
    if (isScratch()) {
      panel.note('This is the scratch note already.');
      return;
    }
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
    closeStage();
    everSaved = false;
    promise = null;
    try {
      await loadScratch();
    } catch (e) {
      setMessage(String(e));
    }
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
    closeStage();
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
    prefab = null;
    closeStage();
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
    closeStage();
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
    closeStage();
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

  // ---- what the prompt wrote -----------------------------------------------
  // The prompt's writes (`coqui:write` and the rest) are queued by the backend and applied together by `:w`.
  // What the app says about what it did goes in the prompt's log, set apart. With the prompt closed there is nowhere to
  // read it, so it is shown on the message line instead: a refusal or an error must not be lost.
  const report = (text) => {
    if (panel.isOpen()) panel.note(text);
    else setMessage(text);
  };
  const plural = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`;
  /**
   * After the vault changed under the page: show the note on screen again, as the vault has it now (only when it is not
   * being edited). It is read back, not saved first: what the page holds is the note as it was, and saving that would put
   * it back. Says whether it did.
   */
  async function reloadIfTouched(notes) {
    if (mode !== 'view' || staged || !notes.some((n) => n.id === note.id)) return false;
    const fresh = await call('get_note', { id: note.id });
    if (!fresh) return false;
    await showLoaded(fresh);
    return true;
  }

  /** The fields of a note as plain name and text, to compare a note with what a draft started from. */
  const plainFields = (fields) => JSON.stringify(fields.filter((f) => f.name.trim()).map((f) => [f.name.trim(), f.text]));

  /** Whether the note on screen is still the one (and as it was) when the prompt first wrote to it. */
  function screenDraftIsCurrent(d) {
    syncFromEditor();
    return note.id === d.id && note.content === d.base.content && plainFields(note.fields) === plainFields(d.base.fields);
  }

  /** The note on screen is not in the vault (the scratch note, or one not saved yet): what the prompt wrote is put in its editor. */
  async function applyScreenDraft(work) {
    note.content = work.content;
    note.fields = work.fields.map(fieldShape);
    if (view) view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: note.content } });
    if (mode === 'edit') paintFields();
    else await paintView();
    paintModeline();
  }

  /** The backend's scratch note was changed (by a `:w` or an undo): show it if it is on screen, else redraw the preview of it. */
  async function afterScratchChanged(held) {
    if (!held) return;
    if (isScratch()) await applyScreenDraft(held);
    else await paintPreview();
  }

  /** `:w` with writes pending applies them. Returns whether there were any, in which case `:w` has done all it does. */
  async function applyPending() {
    let s;
    try {
      s = await invoke('events_summary');
    } catch {
      return false; // no vault: nothing can be pending
    }
    if (s.count === 0) return false;
    if (mode === 'edit' && s.notes.some((n) => n.id === note.id)) {
      report('The pending writes include this note. Leave the editor (Esc Esc) first.');
      return true;
    }
    const stale = s.screen.find((d) => !screenDraftIsCurrent(d));
    if (stale) {
      report(`"${stale.title}" is not as it was when the prompt first wrote to it, so nothing was applied. discard the writes, or write again.`);
      return true;
    }
    if (s.permissions.length) {
      const ok = await confirmDialog(
        'Change who can see these notes?',
        `The pending writes change coqui:permissions of: ${s.permissions.join(', ')}. That decides what MCP clients can read.`,
        'Apply',
      );
      if (!ok) {
        report('Nothing was applied. The writes are still pending.');
        return true;
      }
    }
    try {
      const r = await invoke('events_commit');
      await reloadIfTouched(r.notes);
      for (const d of r.screen) await applyScreenDraft(d.work);
      await afterScratchChanged(r.tmp);
      const names = [...r.notes.map((n) => `${n.title} (${n.before} → ${n.after} characters)`), ...r.screen.map((n) => n.title)];
      const said = `Applied ${plural(r.events, 'write')} to ${plural(names.length, 'note')}: ${names.join(', ')}.${r.notes.length ? ' undo puts them back.' : ''}`;
      // the note on screen shows what changed: that is the answer. The prompt's log keeps the record, and nothing else is said.
      panel.note(said);
    } catch (e) {
      report(String(e));
    }
    return true;
  }

  async function discardPending() {
    try {
      panel.note(`Discarded ${plural(await invoke('events_discard'), 'pending write')}.`);
    } catch (e) {
      report(String(e));
    }
  }

  async function undoWrites() {
    try {
      const r = await invoke('events_undo');
      await reloadIfTouched(r.notes);
      await afterScratchChanged(r.tmp);
      const said = `Undid ${plural(r.events, 'write')} to ${plural(r.notes.length, 'note')}: ${r.notes.map((n) => n.title).join(', ')}.`;
      panel.note(said);
    } catch (e) {
      report(String(e));
    }
  }

  /** Run a command with the arguments it was given. Each command takes what it needs and ignores the rest. */
  async function runCommandWith(name, args = []) {
    if (name === 'w' || name === 'write') {
      // with the scratch note showing at the end of this note, `:w` is the merge
      if (previewShown()) await mergeScratch();
      else if (!(await applyPending())) await save();
    } else if (name === 'c' || name === 'close') await closeNote();
    else if (name === 'merge') await mergeScratch();
    else if (name === 'discard') await discardPending();
    else if (name === 'undo') await undoWrites();
    else if (name === 'saveas' || name === 'sav') openSaveAs();
    else if (name === 'lock') await lockVault();
    else if (name === 'o' || name === 'open') await openNote(args.join(' '));
    else if (name === 'journal') await openJournal(args[0] || '');
    else if (name === 'chat') await openChat();
    else if (name === 'mcp') await mcpCommand(args[0] || '');
    else if (name === 'panel') panel.toggle();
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
  Vim.defineEx('merge', 'merge', () => enqueue(() => runCommand('merge')));
  Vim.defineEx('journal', 'journal', (cm, params) => enqueue(() => runCommand(`journal ${params.argString || ''}`)));
  Vim.defineEx('chat', 'chat', () => enqueue(() => runCommand('chat')));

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
  const onKey = (e) => {
    if (staged) {
      // Esc gives the stage up (an open Annotate form takes its own Esc first)
      if (e.key === 'Escape' && !dialogEl.open) {
        e.preventDefault();
        closeStage();
      }
      return;
    }
    if (mode !== 'view') return;
    if (e.target.closest && e.target.closest('input, textarea, dialog, .cm-editor')) return;
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === 'i') {
      e.preventDefault();
      enterEdit();
    } else if (e.key === ':') {
      e.preventDefault();
      openCmd();
    } else if (e.key === '~') {
      e.preventDefault();
      panel.focus();
    }
  };
  // Ctrl+` shows or hides the command panel, from anywhere on the page
  const onPanelKey = (e) => {
    if (e.ctrlKey && e.key === '`') {
      e.preventDefault();
      panel.toggle();
    }
  };
  document.addEventListener('keydown', onPanelKey);
  const onScroll = () => {
    if (mode === 'view' || staged) paintModeline();
  };
  const onEscape = (e) => {
    if (e.key !== 'Escape') {
      if (!e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey) doubleEsc.reset();
      return;
    }
    if (dialogEl.open || !cmdForm.hidden || staged) return;
    if (mode === 'edit') {
      if (doubleEsc.press()) {
        e.preventDefault();
        e.stopPropagation();
        enqueue(exitEdit);
      }
      return;
    }
    if (mode === 'view' && !isScratch() && doubleEsc.press()) {
      e.preventDefault();
      e.stopPropagation();
      enqueue(async () => {
        await loadScratch();
        await paintView();
        paintModeline();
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
    unlistenDeleteNote.then((off) => off());
    unlistenDeleteVault.then((off) => off());
    unlistenPasteImage.then((off) => off());
    unlistenSave.then((off) => off());
    document.removeEventListener('keydown', onEscape, true);
    document.removeEventListener('keydown', onKey);
    document.removeEventListener('keydown', onPanelKey);
    viewEl.removeEventListener('scroll', onScroll);
    closeStage();
    root.removeEventListener('mousemove', hintEdge);
    root.removeEventListener('mousedown', startResize);
    root.style.cursor = '';
    if (view) view.destroy();
    teardown = null;
  };

  loadScratch()
    .catch((e) => setMessage(String(e)))
    .then(() => paintView())
    .then(paintModeline);
  refreshSidebar();
  void loadSettings();
  if (notice) setMessage(notice);
}
