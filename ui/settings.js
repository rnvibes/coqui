// Application settings stored as fields on the `@:/settings` note.

import { invoke } from '@tauri-apps/api/core';
import { el } from './dom.js';

export const SETTINGS_TITLE = '@:/settings';
export const THEME_KEY = 'ui.theme';
export const THEME_FIELD = 'coqui:theme';
export const THEME_STYLE_ID = 'coqui-theme';
export const MONO_SMOOTHING_KEY = 'font.mono.smoothing';
export const MONO_SMOOTHING_OPTIONS = [
  ['', 'Default (auto)'],
  ['antialiased', 'Antialiased'],
  ['none', 'Aliased (none)'],
];

export const SANS_FONTS = [
  ['', 'Default (Barlow Semi Condensed)'],
  ['"Barlow Semi Condensed", sans-serif', 'Barlow Semi Condensed'],
  ['system-ui, sans-serif', 'System UI'],
  ['-apple-system, BlinkMacSystemFont, sans-serif', 'San Francisco (macOS)'],
  ['Georgia, serif', 'Georgia'],
  ['"Times New Roman", serif', 'Times New Roman'],
  ['"Helvetica Neue", Arial, sans-serif', 'Helvetica Neue'],
  ['Inter, system-ui, sans-serif', 'Inter'],
];

export const MONO_FONTS = [
  ['', 'Default (System Monospace)'],
  ['ui-monospace, monospace', 'System Monospace'],
  ['"SF Mono", Menlo, monospace', 'SF Mono'],
  ['Menlo, monospace', 'Menlo'],
  ['Monaco, monospace', 'Monaco'],
  ['Consolas, monospace', 'Consolas'],
  ['"JetBrains Mono", monospace', 'JetBrains Mono'],
  ['"Fira Code", monospace', 'Fira Code'],
  ['"Courier New", monospace', 'Courier New'],
];

export const FONT_WEIGHTS = [
  ['', 'Default'],
  ['100', '100 Thin'],
  ['200', '200 ExtraLight'],
  ['300', '300 Light'],
  ['400', '400 Regular'],
  ['500', '500 Medium'],
  ['600', '600 SemiBold'],
  ['700', '700 Bold'],
  ['800', '800 ExtraBold'],
  ['900', '900 Black'],
];

export const FONT_SETTINGS = [
  {
    key: 'font.system',
    sizeKey: 'font.system.size',
    lineHeightKey: 'font.system.line-height',
    weightKey: 'font.system.weight',
    varName: '--font-system',
    sizeVarName: '--font-system-size',
    lineHeightVarName: '--font-system-line-height',
    weightVarName: '--font-system-weight',
    label: 'System Font',
    hint: 'Terminal and Coqui app',
    options: SANS_FONTS,
  },
  {
    key: 'font.baseline',
    sizeKey: 'font.baseline.size',
    lineHeightKey: 'font.baseline.line-height',
    weightKey: 'font.baseline.weight',
    varName: '--font-baseline',
    sizeVarName: '--font-baseline-size',
    lineHeightVarName: '--font-baseline-line-height',
    weightVarName: '--font-baseline-weight',
    label: 'Baseline Font',
    hint: 'Default font for notes',
    options: SANS_FONTS,
  },
  {
    key: 'font.mono',
    sizeKey: 'font.mono.size',
    lineHeightKey: 'font.mono.line-height',
    weightKey: 'font.mono.weight',
    varName: '--font-mono',
    sizeVarName: '--font-mono-size',
    lineHeightVarName: '--font-mono-line-height',
    weightVarName: '--font-mono-weight',
    label: 'Fixed Width Font',
    hint: 'Code, editor, REPL, and monospace',
    options: MONO_FONTS,
  },
];

function formatSize(raw) {
  const s = (raw || '').trim();
  if (!s) return '';
  return /^\d+(?:\.\d+)?$/.test(s) ? `${s}px` : s;
}

/** Apply settings fields from `@:/settings` to the document root CSS custom properties. */
export function applySettings(fields = []) {
  if (typeof document === 'undefined') return;
  const rootStyle = document.documentElement.style;
  const byKey = new Map(fields.map((f) => [f.name, f.text ?? '']));
  for (const { key, sizeKey, lineHeightKey, weightKey, varName, sizeVarName, lineHeightVarName, weightVarName } of FONT_SETTINGS) {
    const val = (byKey.get(key) || '').trim();
    if (val) rootStyle.setProperty(varName, val);
    else rootStyle.removeProperty(varName);

    const sizeVal = formatSize(byKey.get(sizeKey));
    if (sizeVal) rootStyle.setProperty(sizeVarName, sizeVal);
    else rootStyle.removeProperty(sizeVarName);

    const lineHeightVal = (byKey.get(lineHeightKey) || '').trim();
    if (lineHeightVal) rootStyle.setProperty(lineHeightVarName, lineHeightVal);
    else rootStyle.removeProperty(lineHeightVarName);

    const weightVal = (byKey.get(weightKey) || '').trim();
    if (weightVal) rootStyle.setProperty(weightVarName, weightVal);
    else rootStyle.removeProperty(weightVarName);
  }
  const smoothing = (byKey.get(MONO_SMOOTHING_KEY) || '').trim();
  if (smoothing) {
    rootStyle.setProperty('--font-mono-smoothing', smoothing);
  } else {
    rootStyle.removeProperty('--font-mono-smoothing');
  }
  void applyThemeByTitle(byKey.get(THEME_KEY) || '');
}

export function isThemeNote(note) {
  if (!note || note.content_type !== 'text/css') return false;
  return (note.fields || []).some(
    (f) => f.name === THEME_FIELD && (f.text ?? '').trim().toLowerCase() === 'true',
  );
}

export function setThemeCss(css = '') {
  if (typeof document === 'undefined') return;
  let styleEl = document.getElementById(THEME_STYLE_ID);
  if (!css) {
    if (styleEl) styleEl.textContent = '';
    return;
  }
  if (!styleEl) {
    styleEl = document.createElement('style');
    styleEl.id = THEME_STYLE_ID;
    document.head.appendChild(styleEl);
  }
  styleEl.textContent = css;
}

let activeThemeTitle = '';
let activeThemeRequestId = 0;

async function applyThemeByTitle(rawTitle) {
  const title = (rawTitle || '').trim();
  activeThemeTitle = title;
  const reqId = ++activeThemeRequestId;
  if (!title) {
    setThemeCss('');
    return;
  }
  try {
    const note = await invoke('open_note', { title });
    if (reqId !== activeThemeRequestId) return;
    setThemeCss(isThemeNote(note) ? note.content || '' : '');
  } catch {
    if (reqId === activeThemeRequestId) setThemeCss('');
  }
}

/** Live-reload the active theme stylesheet when its note is saved. */
export function refreshThemeIfActive(note) {
  if (!activeThemeTitle || !note || note.title !== activeThemeTitle) return;
  setThemeCss(isThemeNote(note) ? note.content || '' : '');
}

/** Merge `updates` (`{ [key]: value }`) into an existing `fields` array, dropping empty entries. */
export function mergeSettingFields(existing = [], updates = {}) {
  const next = existing.map((f) => ({ name: f.name, text: f.text ?? '' }));
  for (const [key, raw] of Object.entries(updates)) {
    const val = (raw ?? '').trim();
    const idx = next.findIndex((f) => f.name === key);
    if (!val) {
      if (idx !== -1) next.splice(idx, 1);
    } else if (idx !== -1) {
      next[idx].text = val;
    } else {
      next.push({ name: key, text: val });
    }
  }
  return next;
}

/** Load `@:/settings` if it exists and apply its settings. Returns `null` when not created yet. */
export async function loadSettings() {
  try {
    const note = await invoke('open_note', { title: SETTINGS_TITLE });
    applySettings(note.fields);
    return note;
  } catch {
    return null;
  }
}

/** Save `updates` onto the `@:/settings` note and apply them immediately. */
export async function saveSettings(updates) {
  const current = await loadSettings();
  const base = current || {
    id: crypto.randomUUID(),
    title: SETTINGS_TITLE,
    content: '# Settings\n\nEach field on this note stores an application setting.\n',
    content_type: 'text/vnd.coqui',
    tags: ['Settings'],
    fields: [],
  };
  const saved = await invoke('save_note', {
    note: {
      id: base.id || crypto.randomUUID(),
      title: base.title || SETTINGS_TITLE,
      content: base.content ?? '',
      content_type: base.content_type || 'text/vnd.coqui',
      tags: Array.isArray(base.tags) ? base.tags : ['Settings'],
      fields: mergeSettingFields(base.fields, updates),
    },
  });
  applySettings(saved.fields);
  return saved;
}

/** Build the Settings tab body inside `section` and return a `refresh()` callback. */
export function mountSettingsPanel(section, { onSaved } = {}) {
  section.classList.add('settings-panel');
  const form = el('form', '');
  const grid = el('div', '', { className: 'settings-grid' });
  const controls = {};

  for (const spec of FONT_SETTINGS) {
    const id = `setting-${spec.key.replace(/\./g, '-')}`;
    const label = el('label', spec.label, { htmlFor: id, title: spec.hint });
    const select = el('select', '', { id, name: spec.key, title: spec.hint });
    for (const [value, text] of spec.options) {
      select.append(el('option', text, { value }));
    }
    const size = el('input', '', {
      type: 'number',
      name: spec.sizeKey,
      min: '8',
      max: '48',
      step: '1',
      placeholder: 'px',
      'aria-label': `${spec.label} size (px)`,
    });
    const lineHeight = el('input', '', {
      type: 'number',
      name: spec.lineHeightKey,
      min: '0.8',
      max: '4',
      step: '0.05',
      placeholder: 'lh',
      'aria-label': `${spec.label} line height`,
    });
    const weight = el('select', '', {
      name: spec.weightKey,
      'aria-label': `${spec.label} weight`,
    });
    for (const [value, text] of FONT_WEIGHTS) {
      weight.append(el('option', text, { value }));
    }
    controls[spec.key] = select;
    controls[spec.sizeKey] = size;
    controls[spec.lineHeightKey] = lineHeight;
    controls[spec.weightKey] = weight;
    grid.append(label, select, size, lineHeight, weight);
  }

  const smoothingId = 'setting-font-mono-smoothing';
  const smoothingLabel = el('label', 'Fixed Width Smoothing', { htmlFor: smoothingId });
  const smoothingSelect = el('select', '', { id: smoothingId, name: MONO_SMOOTHING_KEY });
  for (const [value, text] of MONO_SMOOTHING_OPTIONS) {
    smoothingSelect.append(el('option', text, { value }));
  }
  grid.append(smoothingLabel, smoothingSelect);

  const themeId = 'setting-ui-theme';
  const themeLabel = el('label', 'Theme', {
    htmlFor: themeId,
    title: 'Active text/css note with coqui:theme = true',
  });
  const themeSelect = el('select', '', {
    id: themeId,
    name: THEME_KEY,
    title: 'Active text/css note with coqui:theme = true',
  });
  themeSelect.append(el('option', 'Default', { value: '' }));
  grid.append(themeLabel, themeSelect);

  const actions = el('div', '', { className: 'settings-actions' });
  const saveBtn = el('button', 'Save', { type: 'submit' });
  const resetBtn = el('button', 'Reset', { type: 'button' });
  const status = el('span', `Stored on ${SETTINGS_TITLE}`);
  actions.append(saveBtn, resetBtn, status);
  form.append(grid, actions);
  section.append(form);

  const fill = (note) => {
    const byKey = new Map((note?.fields || []).map((f) => [f.name, f.text ?? '']));
    for (const spec of FONT_SETTINGS) {
      const val = (byKey.get(spec.key) || '').trim();
      const select = controls[spec.key];
      if (val && ![...select.options].some((o) => o.value === val)) {
        select.append(el('option', val, { value: val }));
      }
      select.value = val;
      const rawSize = (byKey.get(spec.sizeKey) || '').trim().replace(/px$/i, '');
      controls[spec.sizeKey].value = rawSize;
      controls[spec.lineHeightKey].value = (byKey.get(spec.lineHeightKey) || '').trim();
      controls[spec.weightKey].value = (byKey.get(spec.weightKey) || '').trim();
    }
    smoothingSelect.value = (byKey.get(MONO_SMOOTHING_KEY) || '').trim();
    const themeVal = (byKey.get(THEME_KEY) || '').trim();
    if (themeVal && ![...themeSelect.options].some((o) => o.value === themeVal)) {
      themeSelect.append(el('option', themeVal, { value: themeVal }));
    }
    themeSelect.value = themeVal;
  };

  const commit = async (updates) => {
    status.textContent = 'Saving…';
    try {
      const saved = await saveSettings(updates);
      fill(saved);
      onSaved?.(saved);
      status.textContent = `Saved to ${SETTINGS_TITLE}`;
    } catch (e) {
      status.textContent = String(e);
    }
  };

  form.addEventListener('submit', (e) => {
    e.preventDefault();
    const updates = {
      [MONO_SMOOTHING_KEY]: smoothingSelect.value,
      [THEME_KEY]: themeSelect.value,
    };
    for (const spec of FONT_SETTINGS) {
      updates[spec.key] = controls[spec.key].value;
      updates[spec.sizeKey] = controls[spec.sizeKey].value;
      updates[spec.lineHeightKey] = controls[spec.lineHeightKey].value;
      updates[spec.weightKey] = controls[spec.weightKey].value;
    }
    void commit(updates);
  });

  resetBtn.addEventListener('click', () => {
    smoothingSelect.value = '';
    themeSelect.value = '';
    const updates = {
      [MONO_SMOOTHING_KEY]: '',
      [THEME_KEY]: '',
    };
    for (const spec of FONT_SETTINGS) {
      controls[spec.key].value = '';
      controls[spec.sizeKey].value = '';
      controls[spec.lineHeightKey].value = '';
      controls[spec.weightKey].value = '';
      updates[spec.key] = '';
      updates[spec.sizeKey] = '';
      updates[spec.lineHeightKey] = '';
      updates[spec.weightKey] = '';
    }
    void commit(updates);
  });

  let systemFontsLoaded = false;
  const loadSystemFontOptions = async () => {
    if (systemFontsLoaded) return;
    systemFontsLoaded = true;
    try {
      const names = await invoke('system_fonts');
      if (!Array.isArray(names) || names.length === 0) return;
      for (const spec of FONT_SETTINGS) {
        const select = controls[spec.key];
        const fallback = spec.key === 'font.mono' ? 'monospace' : 'sans-serif';
        const group = el('optgroup', '', { label: 'System Fonts' });
        const existingLabels = new Set([...select.options].map((o) => o.textContent));
        for (const name of names) {
          if (existingLabels.has(name)) continue;
          const quoted = `"${name.replace(/"/g, '\\"')}", ${fallback}`;
          group.append(el('option', name, { value: quoted }));
        }
        if (group.children.length > 0) select.append(group);
      }
    } catch {
      // mock or unsupported platform: keep curated options
    }
  };

  const loadThemeOptions = async () => {
    const current = themeSelect.value;
    themeSelect.replaceChildren(el('option', 'Default', { value: '' }));
    try {
      const themes = await invoke('list_themes');
      if (Array.isArray(themes)) {
        for (const t of themes) {
          if (t?.title) themeSelect.append(el('option', t.label || t.title, { value: t.title }));
        }
      }
    } catch {
      // mock or offline: keep Default option
    }
    if (current && ![...themeSelect.options].some((o) => o.value === current)) {
      themeSelect.append(el('option', current, { value: current }));
    }
    themeSelect.value = current;
  };

  return async () => {
    const [, , note] = await Promise.all([loadSystemFontOptions(), loadThemeOptions(), loadSettings()]);
    fill(note);
  };
}
