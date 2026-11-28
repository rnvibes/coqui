// The Chat pages of Settings: what new chats start with, the models, and each model. Both are notes the app keeps for
// itself (the chat defaults, `builtin:template-chat`, and a note to a model, with `model-file`); these pages show the
// fields the app reads off them and change those, one at a time, as the app does (`set_bound`). A field the app does not
// read is left as it is, and is not shown.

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

function section(title, ...children) {
  const s = el('section', '', { className: 'settings-section' });
  if (title) s.append(el('h3', title));
  s.append(...children);
  return s;
}

/** How a model is, in a word: `loaded`, `unloaded`, `failed`, `file missing`. */
export function modelState(m) {
  if (!m.found) return 'file missing';
  return m.status.startsWith('failed') ? 'failed' : m.status;
}

export function stateBadge(m) {
  const state = modelState(m);
  return el('span', state, { className: `settings-model-state is-${state.split(' ')[0]}` });
}

/**
 * `call` asks the app, `setMessage` says what went wrong, `confirm(heading, text, label)` asks before a model is removed,
 * `onAddModel` opens the model setup, `go(page)` shows another page (and draws the menu again).
 */
export function createModels({ call, setMessage, confirm, onAddModel, go }) {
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

  /** The models, the chat defaults, and what a blank setting of a new chat comes to. */
  async function load() {
    try {
      const [models, defaults, inherited] = await Promise.all([
        call('model_list'),
        call('get_note', { id: CHAT_DEFAULTS_ID }),
        call('chat_inherited_settings', { noteId: CHAT_DEFAULTS_ID }).catch(() => []),
      ]);
      return { models: Array.isArray(models) ? models : [], defaults, inherited: Array.isArray(inherited) ? inherited : [] };
    } catch (e) {
      setMessage?.(String(e));
      return { models: [], defaults: null, inherited: [] };
    }
  }

  function defaultsPage({ models, defaults, inherited }) {
    if (!defaults) return [el('p', 'The chat defaults could not be read.', { className: 'settings-hint' })];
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

    const prompt = el('textarea', '', { className: 'settings-prompt', rows: 8 });
    prompt.value = plain(defaults, 'system-prompt');
    prompt.dataset.field = 'system-prompt';
    prompt.addEventListener('change', () => void set(CHAT_DEFAULTS_ID, 'fields.system-prompt', prompt.value));

    const from = (name) => inherited.find(([n]) => n === name)?.[1] ?? '';
    return [
      el('p', 'What a chat starts with when it is made. A chat is a note of yours, and its own fields can change any of it.', { className: 'settings-hint' }),
      section(
        '',
        row('Model', pick),
        row('Thinking', thinking),
        row('Context window', input(defaults, 'context-window', 'number', from('context-window'))),
        row('Max tokens', input(defaults, 'max-tokens', 'number', from('max-tokens'))),
      ),
      section('System prompt', prompt),
    ];
  }

  function addButton() {
    const add = el('button', 'Add model…', { type: 'button', className: 'settings-add-model' });
    add.addEventListener('click', () => onAddModel?.());
    return add;
  }

  function listPage({ models }) {
    const out = [el('p', 'The models the vault knows: a GGUF file, and how it is run. Their files stay where they are.', { className: 'settings-hint' })];
    if (!models.length) out.push(el('p', 'No model yet. Add one to chat.', { className: 'settings-hint' }));
    const list = el('div', '', { className: 'settings-model-list' });
    for (const m of models) {
      const item = el('button', '', { type: 'button', className: 'settings-model-item' });
      item.dataset.model = m.note.id;
      const facts = [plain(m.note, 'parameters'), plain(m.note, 'quantization'), size(plain(m.note, 'file-size'))].filter(Boolean).join(' · ');
      item.append(el('span', m.note.title, { className: 'settings-model-name' }), el('span', facts, { className: 'settings-model-facts' }), stateBadge(m));
      item.addEventListener('click', () => go(`model:${m.note.id}`));
      list.append(item);
    }
    out.push(list, addButton());
    return out;
  }

  function modelPage({ models }, id) {
    const m = models.find((x) => x.note.id === id);
    if (!m) return [el('p', 'This model is no longer in the vault.', { className: 'settings-hint' })];
    const { note } = m;

    const about = el('dl', '', { className: 'settings-model-about' });
    for (const [name, label] of ABOUT) {
      const v = name === 'file-size' ? size(plain(note, name)) : plain(note, name);
      if (v) about.append(el('dt', label), el('dd', v));
    }
    about.append(el('dt', 'State'), el('dd', '', {}));
    about.lastChild.append(stateBadge(m));
    if (m.status.startsWith('failed')) about.append(el('dt', 'Failed'), el('dd', m.status.replace(/^failed: /, '')));

    const name = el('input', '', { type: 'text', className: 'settings-text' });
    name.value = note.title;
    name.dataset.field = 'title';
    name.addEventListener('change', async () => {
      const title = name.value.trim();
      if (!title || title === note.title) return void (name.value = note.title);
      if (await set(note.id, 'title', title)) go(`model:${note.id}`);
      else name.value = note.title;
    });

    const general = [row('Name', name)];
    const running = [];
    for (const [field, label, kind, placeholder] of MODEL_FIELDS) {
      if (field === 'mmproj-model' && !m.chats) continue;
      const r = row(label, input(note, field, kind, placeholder));
      (['path', 'mmproj-model', 'lazy-load', 'unload-after'].includes(field) ? general : running).push(r);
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
        go(`model:${note.id}`);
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
      go('models');
    });
    actions.append(remove);

    const sections = [section('The file', about), section('', ...general)];
    if (m.chats) sections.push(section('Answers', ...running));
    return [...sections, actions];
  }

  return { load, defaultsPage, listPage, modelPage };
}
