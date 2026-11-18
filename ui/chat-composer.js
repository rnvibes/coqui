import { EditorState, Compartment, Prec, StateEffect } from '@codemirror/state';
import { Decoration, EditorView, ViewPlugin, WidgetType, keymap, placeholder } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { vim } from '@replit/codemirror-vim';
import { el, icon } from './dom.js';
import { tagsEditor } from './tags.js';
import { languageFor } from './lang/language.js';

const CHAT_VIM_STORAGE_KEY = 'coqui.chat.vim';
const IMAGE_CMD_RE = /\\image\{([^}\n]+)\}/g;
const NOTE_CMD_RE = /\\note\{([^}\n]+)\}/g;

const refreshImagesEffect = StateEffect.define();

class ChatImageWidget extends WidgetType {
  constructor(url, target) {
    super();
    this.url = url;
    this.target = target;
  }

  eq(other) {
    return other instanceof ChatImageWidget && other.url === this.url && other.target === this.target;
  }

  toDOM() {
    const wrap = el('span', '', {
      className: 'llm-inline-image-chip',
      title: `\\image{${this.target}}`,
    });
    const img = el('img', '', {
      className: 'llm-inline-thumb',
      src: this.url,
      alt: this.target,
    });
    wrap.append(img);
    return wrap;
  }

  ignoreEvent() {
    return false;
  }
}

/**
 * Scan `text` for `\image{target}` spans and return their `{ from, to, target }` ranges.
 * Exported for unit testing.
 */
export function findImageCommands(text) {
  const out = [];
  IMAGE_CMD_RE.lastIndex = 0;
  let m;
  while ((m = IMAGE_CMD_RE.exec(text)) !== null) {
    out.push({ from: m.index, to: m.index + m[0].length, target: m[1] });
  }
  return out;
}

/**
 * Scan `text` for `\note{spec}` spans and return their `{ from, to, spec }` ranges.
 * Exported for unit testing.
 */
export function findNoteCommands(text) {
  const out = [];
  NOTE_CMD_RE.lastIndex = 0;
  let m;
  while ((m = NOTE_CMD_RE.exec(text)) !== null) {
    out.push({ from: m.index, to: m.index + m[0].length, spec: m[1] });
  }
  return out;
}

export function loadChatVimPref() {
  try {
    return localStorage.getItem(CHAT_VIM_STORAGE_KEY) === 'true';
  } catch {
    return false;
  }
}

export function saveChatVimPref(enabled) {
  try {
    localStorage.setItem(CHAT_VIM_STORAGE_KEY, enabled ? 'true' : 'false');
  } catch {
    // ignore storage failures
  }
}

/**
 * Open a modal pre-populated with staged clipboard image metadata so the user can edit
 * title, tags, and fields before saving into the vault or discarding.
 */
export function openPasteImageModal(prep, { call, onSaved, onCancel, setMessage }) {
  const existing = document.querySelector('dialog.paste-image-modal');
  if (existing) existing.close();

  const dialog = el('dialog', '', { className: 'paste-image-modal' });
  const form = el('form', '', { className: 'paste-image-form' });

  const header = el('div', '', { className: 'paste-image-header' });
  const heading = el('strong', 'Save Pasted Image');
  const actions = el('div', '', { className: 'paste-image-actions' });

  const saveBtn = el('button', '', {
    type: 'submit',
    className: 'paste-image-save-btn',
    title: 'Save image note to vault',
    'aria-label': 'Save',
  });
  saveBtn.append(icon('floppy-disk'));

  const cancelBtn = el('button', '', {
    type: 'button',
    className: 'paste-image-cancel-btn',
    title: 'Discard pasted image',
    'aria-label': 'Discard',
  });
  cancelBtn.append(icon('x'));

  actions.append(saveBtn, cancelBtn);
  header.append(heading, actions);

  const errorBox = el('div', '', { className: 'paste-image-error', hidden: true });

  const titleRow = el('label', 'Title: ', { className: 'paste-image-title-row' });
  const titleInput = el('input', '', {
    type: 'text',
    name: 'title',
    value: prep.title || '',
    required: true,
    autocomplete: 'off',
  });
  titleRow.append(titleInput);

  const tags = [...(prep.tags || [])];
  const tagsEd = tagsEditor(() => tags);
  tagsEd.el.className = 'paste-image-tags-row';
  tagsEd.paint();

  let existingNotice = null;
  if (prep.existing_title) {
    existingNotice = el('div', '', { className: 'paste-image-existing' });
    const useExistingBtn = el('button', `Use existing "${prep.existing_title}"`, { type: 'button' });
    useExistingBtn.addEventListener('click', () => {
      dialog.close();
      onSaved(prep.existing_title, false);
    });
    existingNotice.append(el('span', 'This exact image is already in the vault. '), useExistingBtn);
  }

  const previewWrap = el('div', '', { className: 'paste-image-preview' });
  const previewImg = el('img', '', { src: prep.data_url, alt: prep.title || 'Pasted image' });
  previewWrap.append(previewImg);

  const fields = (prep.fields || []).map((f) => ({ name: f.name, text: f.text || '' }));
  const fieldsBox = el('div', '', { className: 'paste-image-fields' });

  function paintFields() {
    fieldsBox.replaceChildren();
    fields.forEach((f, idx) => {
      const row = el('div', '', { className: 'paste-image-field-row' });
      const nameSpan = el('span', `${f.name}:`, { className: 'paste-image-field-name' });
      const valInput = el('input', '', {
        type: 'text',
        value: f.text,
        'aria-label': f.name,
      });
      valInput.addEventListener('input', () => {
        f.text = valInput.value;
      });
      const removeBtn = el('button', 'Remove field', { type: 'button' });
      removeBtn.addEventListener('click', () => {
        fields.splice(idx, 1);
        paintFields();
      });
      row.append(nameSpan, valInput, removeBtn);
      fieldsBox.append(row);
    });

    const addRow = el('div', '', { className: 'paste-image-field-add' });
    const addLabel = el('span', 'Add a new field:');
    const newName = el('input', '', { type: 'text', placeholder: 'field name', autocomplete: 'off' });
    const newVal = el('input', '', { type: 'text', placeholder: 'field value', autocomplete: 'off' });
    const addBtn = el('button', '+ ADD', { type: 'button' });
    const addField = () => {
      const n = newName.value.trim();
      if (!n) return;
      fields.push({ name: n, text: newVal.value });
      paintFields();
    };
    addBtn.addEventListener('click', addField);
    newVal.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        addField();
      }
    });
    addRow.append(addLabel, newName, newVal, addBtn);
    fieldsBox.append(addRow);
  }
  paintFields();

  form.append(header, errorBox, titleRow, tagsEd.el);
  if (existingNotice) form.append(existingNotice);
  form.append(previewWrap, fieldsBox);
  dialog.append(form);

  const closeDiscard = () => {
    dialog.close();
    dialog.remove();
    onCancel?.();
  };

  cancelBtn.addEventListener('click', closeDiscard);
  dialog.addEventListener('cancel', (e) => {
    e.preventDefault();
    closeDiscard();
  });

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const title = titleInput.value.trim();
    if (!title) {
      errorBox.textContent = 'Title cannot be empty.';
      errorBox.hidden = false;
      titleInput.focus();
      return;
    }
    saveBtn.disabled = true;
    errorBox.hidden = true;
    try {
      const saved = await call('commit_pasted_image', {
        title,
        tags,
        fields: fields.filter((f) => f.name.trim()).map((f) => ({ name: f.name.trim(), text: f.text })),
        mime: prep.mime,
        bytes: prep.bytes,
      });
      dialog.close();
      dialog.remove();
      onSaved(saved.title, true);
    } catch (err) {
      saveBtn.disabled = false;
      errorBox.textContent = String(err);
      errorBox.hidden = false;
      setMessage?.(String(err));
    }
  });

  document.body.append(dialog);
  dialog.showModal();
  titleInput.focus();
  titleInput.select();
}

/**
 * Create the CodeMirror-powered chat composer for `vnd.note-chat` notes.
 * Supports:
 * - Inline 128x128 thumbnails for resolved `\image{...}` commands (backspacing reveals raw text; re-closing restores thumbnail)
 * - Live Vim mode toggle persisted in localStorage
 * - Cmd+V image paste -> editable note modal before saving to vault
 */
export function buildChatComposer({ call, getMediaNoteUrl, getContextWindow, onSubmit, onRefreshSidebar, setMessage }) {
  const form = el('form', '', { className: 'llm-composer' });
  const editorHost = el('div', '', { className: 'llm-composer-editor' });
  const controls = el('div', '', { className: 'llm-composer-controls' });

  let vimEnabled = loadChatVimPref();
  const vimCompartment = new Compartment();
  const resolvedCache = new Map(); // target -> url | null
  const noteCache = new Map(); // spec -> { ok, output }
  const pendingLookups = new Set();
  const pendingNotes = new Set();

  // a switch: a label that says what it is, and the checkbox drawn as a pill (see `.llm-vim-switch` in layout.css)
  const vimBtn = el('input', '', {
    type: 'checkbox',
    checked: vimEnabled,
    title: 'Toggle Vim keybindings in chat input',
    'aria-label': 'Vim keybindings',
  });
  const vimSwitch = el('label', '', { className: 'llm-vim-switch', title: 'Toggle Vim keybindings in chat input' });
  vimSwitch.append(el('span', 'Vim'), vimBtn);

  const sendBtn = el('button', 'Send', { type: 'submit', className: 'llm-send-btn' });
  controls.append(vimSwitch, sendBtn);
  form.append(editorHost, controls);

  let editorView = null;
  let disabled = false;

  const resolveSync = (target) => {
    const trimmed = target.trim();
    if (!trimmed) return null;
    const noteUrl = getMediaNoteUrl?.(trimmed) ?? null;
    if (noteUrl) {
      resolvedCache.set(trimmed, noteUrl);
      return noteUrl;
    }
    if (resolvedCache.has(trimmed)) {
      return resolvedCache.get(trimmed);
    }
    if (!pendingLookups.has(trimmed)) {
      pendingLookups.add(trimmed);
      void call('resolve_image_preview', { target: trimmed })
        .then((url) => {
          resolvedCache.set(trimmed, url || null);
        })
        .catch(() => {
          resolvedCache.set(trimmed, null);
        })
        .finally(() => {
          pendingLookups.delete(trimmed);
          if (editorView) {
            editorView.dispatch({ effects: refreshImagesEffect.of(null) });
          }
        });
    }
    return null;
  };

  const resolveNoteSync = (spec) => {
    const trimmed = spec.trim();
    if (!trimmed) return null;
    if (noteCache.has(trimmed)) {
      return noteCache.get(trimmed);
    }
    if (!pendingNotes.has(trimmed)) {
      pendingNotes.add(trimmed);
      const contextWindow = getContextWindow?.() ?? null;
      void call('resolve_note_command', { spec: trimmed, contextWindow })
        .then((res) => {
          if (res && typeof res.ok === 'boolean') {
            noteCache.set(trimmed, res);
          }
        })
        .catch(() => {
          // ignore transient resolution errors
        })
        .finally(() => {
          pendingNotes.delete(trimmed);
          if (editorView) {
            editorView.dispatch({ effects: refreshImagesEffect.of(null) });
          }
        });
    }
    return null;
  };

  function buildImageDecorations(state) {
    const text = state.doc.toString();
    const cmds = findImageCommands(text);
    const noteCmds = findNoteCommands(text);
    const builder = [];
    for (const cmd of cmds) {
      const url = resolveSync(cmd.target);
      if (!url) continue;
      // If any selection head/anchor is strictly inside (from, to), show raw text so the user can edit it
      const editingInside = state.selection.ranges.some((r) => {
        const min = Math.min(r.from, r.to);
        const max = Math.max(r.from, r.to);
        return (min > cmd.from && min < cmd.to) || (max > cmd.from && max < cmd.to);
      });
      if (editingInside) continue;
      builder.push(
        Decoration.replace({
          widget: new ChatImageWidget(url, cmd.target),
          inclusive: false,
        }).range(cmd.from, cmd.to),
      );
    }
    for (const cmd of noteCmds) {
      const res = resolveNoteSync(cmd.spec);
      if (!res) continue;
      if (!res.ok) {
        builder.push(
          Decoration.mark({
            class: 'llm-note-error',
            attributes: { title: res.output },
          }).range(cmd.from, cmd.to),
        );
      } else {
        builder.push(
          Decoration.mark({
            class: 'llm-note-valid',
            attributes: { title: res.output.slice(0, 200) },
          }).range(cmd.from, cmd.to),
        );
      }
    }
    return Decoration.set(builder, true);
  }

  const imagePreviewPlugin = ViewPlugin.fromClass(
    class {
      constructor(view) {
        this.decorations = buildImageDecorations(view.state);
      }
      update(update) {
        if (
          update.docChanged ||
          update.selectionSet ||
          update.transactions.some((tr) => tr.effects.some((e) => e.is(refreshImagesEffect)))
        ) {
          this.decorations = buildImageDecorations(update.state);
        }
      }
    },
    { decorations: (v) => v.decorations },
  );

  // Backspacing immediately after a rendered `\image{...}` widget deletes only the trailing `}`,
  // revealing the raw `\image{name` text so the user can edit or continue deleting naturally.
  const backspaceUnwrapsImage = {
    key: 'Backspace',
    run(view) {
      const sel = view.state.selection.main;
      if (!sel.empty) return false;
      const pos = sel.head;
      const text = view.state.doc.toString();
      const cmds = findImageCommands(text);
      const hit = cmds.find((c) => c.to === pos && resolveSync(c.target));
      if (!hit) return false;
      view.dispatch({
        changes: { from: pos - 1, to: pos, insert: '' },
        selection: { anchor: pos - 1 },
      });
      return true;
    },
  };

  const insertImageCommand = (title) => {
    if (!editorView) return;
    const cmd = `\\image{${title}}`;
    const sel = editorView.state.selection.main;
    editorView.dispatch({
      changes: { from: sel.from, to: sel.to, insert: cmd },
      selection: { anchor: sel.from + cmd.length },
    });
    editorView.focus();
  };

  const handleImagePaste = async (file) => {
    if (disabled) return;
    try {
      let prep = null;
      if (file) {
        const bytes = Array.from(new Uint8Array(await file.arrayBuffer()));
        prep = await call('prepare_pasted_image', { mime: file.type || 'image/png', bytes });
      } else {
        prep = await call('prepare_clipboard_image');
      }
      if (!prep) return;
      openPasteImageModal(prep, {
        call,
        setMessage,
        onSaved: (title, createdNew) => {
          if (createdNew) void onRefreshSidebar?.();
          insertImageCommand(title);
        },
        onCancel: () => {
          editorView?.focus();
        },
      });
    } catch (err) {
      setMessage?.(String(err));
    }
  };

  const onPaste = (e) => {
    const items = [...(e.clipboardData?.items || [])];
    const imgItem = items.find((it) => it.kind === 'file' && it.type.startsWith('image/'));
    const file = imgItem?.getAsFile() || [...(e.clipboardData?.files || [])].find((f) => f.type.startsWith('image/'));
    if (file) {
      e.preventDefault();
      void handleImagePaste(file);
      return true;
    }
    const plain = e.clipboardData?.getData('text/plain') || '';
    if (!plain) {
      e.preventDefault();
      void handleImagePaste(null);
      return true;
    }
    return false;
  };

  const submitKeymap = Prec.highest(
    keymap.of([
      backspaceUnwrapsImage,
      {
        key: 'Enter',
        run() {
          if (!disabled) form.requestSubmit();
          return true;
        },
      },
      {
        key: 'Shift-Enter',
        run(view) {
          const sel = view.state.selection.main;
          view.dispatch({
            changes: { from: sel.from, to: sel.to, insert: '\n' },
            selection: { anchor: sel.from + 1 },
          });
          return true;
        },
      },
    ]),
  );

  const state = EditorState.create({
    doc: '',
    extensions: [
      vimCompartment.of(vimEnabled ? [vim()] : []),
      history(),
      keymap.of([...defaultKeymap, ...historyKeymap]),
      submitKeymap,
      languageFor('text/vnd.coqui'),
      placeholder('Ask a question or paste a blob of text'),
      EditorView.lineWrapping,
      imagePreviewPlugin,
      EditorView.domEventHandlers({
        paste: onPaste,
        keydown(e) {
          e.stopPropagation();
          return false;
        },
      }),
    ],
  });

  editorView = new EditorView({ state, parent: editorHost });

  vimBtn.addEventListener('change', () => {
    vimEnabled = vimBtn.checked;
    saveChatVimPref(vimEnabled);
    editorView.dispatch({
      effects: vimCompartment.reconfigure(vimEnabled ? [vim()] : []),
    });
    editorView.focus();
  });

  form.addEventListener('submit', (e) => {
    e.preventDefault();
    if (disabled) return;
    const text = editorView.state.doc.toString();
    if (!text.trim()) return;
    editorView.dispatch({ changes: { from: 0, to: editorView.state.doc.length, insert: '' } });
    disabled = true;
    sendBtn.disabled = true;
    vimBtn.disabled = true;
    sendBtn.textContent = 'Thinking…';
    onSubmit(text);
  });

  return {
    el: form,
    focus: () => editorView?.focus(),
    destroy: () => editorView?.destroy(),
  };
}
