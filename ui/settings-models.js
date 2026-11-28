// The Models part of the Settings panel: what new chats start with, and each model the vault knows. Both are notes the
// app keeps for itself (the chat defaults, `builtin:template-chat`, and a note to a model, with `model-file`); this shows
// the fields the app reads off them and changes those, one at a time, as the app does (`set_bound`). A field the app does
// not read is left as it is, and is not shown.

import { el } from './dom.js';

export const CHAT_DEFAULTS_ID = 'builtin:template-chat';

/** What a model's note says of its file, as read from it: shown, not changed. */
const ABOUT = [
  ['model-file', 'File'],
  ['architecture', 'Architecture'],
  ['parameters', 'Parameters'],
  ['quantization', 'Quantization'],
  ['capabilities', 'Can'],
  ['context-max', 'Longest context'],
  ['file-size', 'Size'],
];

/** What a model's note sets, and how. */
const MODEL_FIELDS = [
  ['path', 'Path', 'text', 'the full path of the .gguf'],
  ['mmproj-model', 'Projector', 'text', 'none'],
  ['context-window', 'Context window', 'number'],
  ['max-tokens', 'Max tokens', 'number'],
  ['temperature', 'Temperature', 'number'],
  ['top-p', 'Top P', 'number'],
  ['top-k', 'Top K', 'number'],
  ['min-p', 'Min P', 'number'],
  ['repeat-penalty', 'Repeat penalty', 'number'],
  ['lazy-load', 'Load at first question', 'bool'],
  ['unload-after', 'Unload after (seconds)', 'number', 'never'],
];

const plain = (note, name) => (note?.fields?.find((f) => f.name === name)?.text ?? '').toString().trim().replace(/^"(.*)"$/, '$1');

function size(bytes) {
  const n = Number(bytes);
  if (!n) return '';
  return n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${Math.round(n / 1e6)} MB`;
}

function row(label, control) {
  const r = el('label', '', { className: 'settings-row' });
  r.append(el('span', label, { className: 'settings-label' }), control);
  return r;
}

/**
 * `call` asks the app, `setMessage` says what went wrong or was done, `confirm(heading, text, label)` asks before a model
 * is removed, `onAddModel` opens the model setup. Returns `{ root, refresh }`.
 */
export function createModelsSection({ call, setMessage, confirm, onAddModel }) {
  const root = el('div', '', { className: 'settings-models' });

  /** Set one field (or the title) of a note; the note as saved, or null when the app said no. */
  async function set(noteId, prop, value) {
    try {
      return await call('set_bound', { noteId, prop, control: { type: 'text', checked: false, value } });
    } catch (e) {
      setMessage?.(String(e));
      return null;
    }
  }

  function input(note, name, kind, placeholder) {
    if (kind === 'bool') {
      const box = el('input', '', { type: 'checkbox' });
      box.checked = !['false', 'off', 'no', '0', '#f'].includes(plain(note, name).toLowerCase());
      box.dataset.field = name;
      box.addEventListener('change', () => void set(note.id, `fields.${name}`, box.checked ? 'true' : 'false'));
      return box;
    }
    const box = el('input', '', { type: 'text', className: 'settings-text', placeholder: placeholder ?? '' });
    if (kind === 'number') box.inputMode = 'decimal';
    box.value = plain(note, name);
    box.dataset.field = name;
    box.addEventListener('change', async () => {
      if (!(await set(note.id, `fields.${name}`, box.value.trim()))) box.value = plain(note, name);
    });
    return box;
  }

  function defaultsSection(defaults, models, inherited) {
    const s = el('section', '', { className: 'settings-section settings-chat-defaults' });
    s.append(el('h3', 'New chats'));
    const current = plain(defaults, 'model');
    const pick = el('select');
    pick.dataset.field = 'model';
    pick.append(el('option', models.length ? 'Choose a model' : 'No model yet', { value: '' }));
    for (const m of models.filter((m) => m.chats)) pick.append(el('option', m.note.title, { value: m.note.title }));
    if (current && ![...pick.options].some((o) => o.value === current)) pick.append(el('option', `${current} (missing)`, { value: current }));
    pick.value = current;
    pick.addEventListener('change', () => void set(CHAT_DEFAULTS_ID, 'fields.model', pick.value));

    const thinking = el('input', '', { type: 'checkbox' });
    thinking.checked = plain(defaults, 'thinking') !== 'off';
    thinking.dataset.field = 'thinking';
    thinking.addEventListener('change', () => void set(CHAT_DEFAULTS_ID, 'fields.thinking', thinking.checked ? 'on' : 'off'));

    const prompt = el('textarea', '', { className: 'settings-prompt', rows: 5 });
    prompt.value = plain(defaults, 'system-prompt');
    prompt.dataset.field = 'system-prompt';
    prompt.addEventListener('change', () => void set(CHAT_DEFAULTS_ID, 'fields.system-prompt', prompt.value));

    const from = (name) => inherited.find(([n]) => n === name)?.[1] ?? '';
    s.append(
      row('Model', pick),
      row('Thinking', thinking),
      row('Context window', input(defaults, 'context-window', 'number', from('context-window'))),
      row('Max tokens', input(defaults, 'max-tokens', 'number', from('max-tokens'))),
      el('span', 'System prompt', { className: 'settings-label' }),
      prompt,
    );
    return s;
  }

  function modelCard(m) {
    const { note } = m;
    const card = el('details', '', { className: 'settings-model' });
    card.dataset.model = note.id;
    const summary = el('summary');
    const state = !m.found ? 'file missing' : m.status.startsWith('failed') ? 'failed' : m.status;
    summary.append(el('span', note.title, { className: 'settings-model-name' }), el('span', state, { className: `settings-model-state is-${state.split(' ')[0]}` }));
    card.append(summary);

    const about = el('dl', '', { className: 'settings-model-about' });
    for (const [name, label] of ABOUT) {
      const v = name === 'file-size' ? size(plain(note, name)) : plain(note, name);
      if (v) about.append(el('dt', label), el('dd', v));
    }
    if (m.status.startsWith('failed')) about.append(el('dt', 'Failed'), el('dd', m.status.replace(/^failed: /, '')));

    const name = el('input', '', { type: 'text', className: 'settings-text' });
    name.value = note.title;
    name.dataset.field = 'title';
    name.addEventListener('change', async () => {
      const title = name.value.trim();
      if (!title || title === note.title) return void (name.value = note.title);
      if (await set(note.id, 'title', title)) await refresh(note.id);
      else name.value = note.title;
    });

    const rows = [row('Name', name)];
    for (const [field, label, kind, placeholder] of MODEL_FIELDS) {
      if (field === 'mmproj-model' && !m.chats) continue;
      rows.push(row(label, input(note, field, kind, placeholder)));
    }

    const actions = el('div', '', { className: 'settings-model-actions' });
    if (m.found && m.chats) {
      const loaded = ['loaded', 'busy', 'loading'].includes(m.status);
      const load = el('button', loaded ? 'Unload' : 'Load', { type: 'button' });
      load.addEventListener('click', async () => {
        load.disabled = true;
        try {
          await call(loaded ? 'model_unload' : 'model_load', { noteId: note.id });
        } catch (e) {
          setMessage?.(String(e));
        }
        await refresh(note.id);
      });
      actions.append(load);
    }
    const remove = el('button', 'Remove', { type: 'button', className: 'settings-model-remove' });
    remove.addEventListener('click', async () => {
      const ok = await confirm(`Remove "${note.title}"?`, 'The vault forgets this model and how it is set. Its file is left where it is.', 'Remove model');
      if (!ok) return;
      try {
        await call('delete_note', { noteId: note.id });
      } catch (e) {
        return setMessage?.(String(e));
      }
      await refresh();
    });
    actions.append(remove);

    card.append(about, ...rows, actions);
    return card;
  }

  /** Read the models and the chat defaults again; `open` is a model whose card stays open. */
  async function refresh(open) {
    const opened = new Set([...root.querySelectorAll('details[open]')].map((d) => d.dataset.model));
    if (open) opened.add(open);
    let models = [];
    let defaults = null;
    let inherited = [];
    try {
      [models, defaults, inherited] = await Promise.all([
        call('model_list'),
        call('get_note', { id: CHAT_DEFAULTS_ID }),
        call('chat_inherited_settings', { noteId: CHAT_DEFAULTS_ID }).catch(() => []),
      ]);
    } catch (e) {
      setMessage?.(String(e));
    }
    models = Array.isArray(models) ? models : [];

    const list = el('section', '', { className: 'settings-section' });
    list.append(el('h3', 'Models'));
    if (!models.length) list.append(el('p', 'No model yet. Add one to chat.', { className: 'settings-hint' }));
    for (const m of models) {
      const card = modelCard(m);
      card.open = opened.has(m.note.id);
      list.append(card);
    }
    const add = el('button', 'Add model…', { type: 'button', className: 'settings-add-model' });
    add.addEventListener('click', () => onAddModel?.());
    list.append(add);

    root.replaceChildren(...(defaults ? [defaultsSection(defaults, models, inherited)] : []), list);
  }

  return { root, refresh };
}
