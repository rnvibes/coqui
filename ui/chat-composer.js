import { EditorState, Compartment, Prec } from '@codemirror/state';
import { EditorView, keymap, placeholder } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { vim } from '@replit/codemirror-vim';
import { el, icon } from './dom.js';
import { tagsEditor } from './tags.js';
import { languageFor } from './lang/language.js';
import { thumbnailPreviews } from './lang/thumbnails.js';

const CHAT_VIM_STORAGE_KEY = 'coqui.chat.vim';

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
 * - Previews of calls `@(...)` as they are typed (see lang/thumbnails.js): `@(image "Vegeta")` shows the image
 * - Live Vim mode toggle persisted in localStorage
 * - Cmd+V image paste -> editable note modal before saving to vault
 */
export function buildChatComposer({ call, onSubmit, onRefreshSidebar, setMessage }) {
  const form = el('form', '', { className: 'llm-composer' });
  const editorHost = el('div', '', { className: 'llm-composer-editor' });
  const controls = el('div', '', { className: 'llm-composer-controls' });

  let vimEnabled = loadChatVimPref();
  const vimCompartment = new Compartment();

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

  // a pasted image, kept in a note, is shown in the post by a call: `@(image "Title")`
  const insertImageCall = (title) => {
    if (!editorView) return;
    const cmd = `@(image "${title.replace(/[\\"]/g, (c) => `\\${c}`)}")`;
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
          insertImageCall(title);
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
      thumbnailPreviews('chat', call),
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
