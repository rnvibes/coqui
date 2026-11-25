// Application settings: the theme and sidebar icon size are fields on the `@:/settings` note; each font setting is a note of
// its own, tagged `font-setting` (see `fontVars`).

import { invoke } from '@tauri-apps/api/core';

export const SETTINGS_TITLE = '@:/settings';
export const THEME_KEY = 'ui.theme';
export const SIDEBAR_ICON_KEY = 'ui.sidebar-icon-size';
/** The aurora's strength (0 to 100), speed and width (percentages of the normal pace and size); empty means the stylesheet's own. */
export const AURORA_KEY = 'ui.aurora';
export const AURORA_SPEED_KEY = 'ui.aurora-speed';
export const AURORA_WIDTH_KEY = 'ui.aurora-width';
/** The theme used when none is chosen: the note the app seeds (see src-tauri/src/builtin.rs). */
export const DEFAULT_THEME = '@:/ui/styles/folio';
export const THEME_FIELD = 'coqui:theme';
export const THEME_STYLE_ID = 'coqui-theme';
/** The tag that marks a note as a font setting; its `role` field says which one. */
export const FONT_SETTING_TAG = 'font-setting';

/**
 * The three font settings and the custom properties each one sets. Empty means "use the theme's": the property is
 * left unset, so the theme (`--font-sans`, `--font-monospace-default`) or the app's own default shows through.
 */
export const FONT_ROLES = {
  system: { family: '--font-system', size: '--font-system-size', lineHeight: '--font-system-line-height', letterSpacing: '--font-system-letter-spacing', weight: '--font-system-weight' },
  baseline: { family: '--font-baseline', size: '--font-baseline-size', lineHeight: '--font-baseline-line-height', letterSpacing: '--font-baseline-letter-spacing', weight: '--font-baseline-weight' },
  mono: { family: '--font-mono', size: '--font-mono-size', lineHeight: '--font-mono-line-height', letterSpacing: '--font-mono-letter-spacing', weight: '--font-mono-weight', smoothing: '--font-mono-smoothing' },
};

function formatSize(raw) {
  const s = (raw || '').trim();
  if (!s) return '';
  return /^-?\d*\.?\d+$/.test(s) ? `${s}px` : s;
}

/**
 * The custom properties the font-setting notes ask for: `{ '--font-baseline-size': '17px', ... }`. A note counts by its
 * `role` field; one with no role, or a role that is not one of the three, is ignored. A field left empty asks for nothing.
 */
export function fontVars(notes = []) {
  const vars = {};
  for (const note of notes) {
    const field = (name) => ((note.fields || []).find((f) => f.name === name)?.text ?? '').toString().trim();
    const props = FONT_ROLES[field('role')];
    if (!props) continue;
    const want = {
      [props.family]: field('font.family'),
      [props.size]: formatSize(field('font.size')),
      [props.lineHeight]: field('font.line-height'),
      [props.letterSpacing]: formatSize(field('font.letter-spacing')),
      [props.weight]: field('font.weight'),
    };
    if (props.smoothing) want[props.smoothing] = field('font.smoothing');
    for (const [name, value] of Object.entries(want)) if (value) vars[name] = value;
  }
  return vars;
}

/** Which font setting each font-setting note is, by its id, as last read. */
let fontRoleOf = {};

/** Set the font custom properties from the font-setting notes, and clear the ones they no longer ask for. */
export function applyFontSettings(notes = []) {
  fontRoleOf = Object.fromEntries(notes.map((n) => [n.id, (n.fields || []).find((f) => f.name === 'role')?.text?.trim()]));
  if (typeof document === 'undefined') return;
  const rootStyle = document.documentElement.style;
  const vars = fontVars(notes);
  for (const props of Object.values(FONT_ROLES)) {
    for (const name of Object.values(props)) {
      if (vars[name]) rootStyle.setProperty(name, vars[name]);
      else rootStyle.removeProperty(name);
    }
  }
}

/** What a generic family is called in a list of fonts. */
const GENERIC_NAMES = {
  'system-ui': 'System UI',
  '-apple-system': 'System UI',
  BlinkMacSystemFont: 'System UI',
  'ui-sans-serif': 'System UI',
  'ui-monospace': 'System Monospace',
  monospace: 'Monospace',
  'sans-serif': 'Sans Serif',
  serif: 'Serif',
};

/** The name of the first family in a CSS font stack: `"SF Mono", Menlo` is `SF Mono`. */
export function firstFontName(stack) {
  const first = (stack || '').split(',')[0].trim().replace(/^(["'])(.*)\1$/, '$2');
  return GENERIC_NAMES[first] ?? first;
}

/** The font a role has when it is not set: the theme's, or the app's. Read with the setting taken off for a moment. */
export function defaultFontName(role) {
  const name = FONT_ROLES[role]?.family;
  if (!name || typeof document === 'undefined') return '';
  const style = document.documentElement.style;
  const set = style.getPropertyValue(name);
  style.removeProperty(name);
  const stack = getComputedStyle(document.documentElement).getPropertyValue(name);
  if (set) style.setProperty(name, set);
  return firstFontName(stack);
}

/** In a page's font menus, the empty choice is named for the font it gives. */
export function nameDefaultFonts(root) {
  for (const select of root.querySelectorAll('select[data-bind="fields.font.family"]')) {
    const empty = select.querySelector('option[value=""]');
    const name = empty && defaultFontName(fontRoleOf[select.dataset.note]);
    if (name) empty.textContent = name;
  }
}

/** Read the font-setting notes (the ones tagged `font-setting`) from the vault and apply them. */
export async function loadFontSettings() {
  try {
    applyFontSettings(await invoke('list_font_settings'));
  } catch {
    // no vault yet: the fonts are the theme's
  }
}

/** Whether a saved note is one of the font settings, so that the page should read them again. */
export const isFontSetting = (note) => Array.isArray(note?.tags) && note.tags.includes(FONT_SETTING_TAG);

/** Apply settings fields from `@:/settings` to the document root CSS custom properties. */
export function applySettings(fields = []) {
  if (typeof document === 'undefined') return;
  const rootStyle = document.documentElement.style;
  const byKey = new Map(fields.map((f) => [f.name, f.text ?? '']));
  const iconSize = formatSize(byKey.get(SIDEBAR_ICON_KEY));
  if (iconSize) rootStyle.setProperty('--sidebar-icon-size', iconSize);
  else rootStyle.removeProperty('--sidebar-icon-size');
  for (const [key, prop] of [[AURORA_KEY, '--aurora-strength'], [AURORA_SPEED_KEY, '--aurora-speed'], [AURORA_WIDTH_KEY, '--aurora-width']]) {
    const n = Number.parseFloat(byKey.get(key));
    if (Number.isFinite(n) && n >= 0) rootStyle.setProperty(prop, String(n / 100));
    else rootStyle.removeProperty(prop);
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
  const title = (rawTitle || '').trim() || DEFAULT_THEME;
  activeThemeTitle = title;
  const reqId = ++activeThemeRequestId;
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
  await loadFontSettings();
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
