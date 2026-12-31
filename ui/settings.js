// Application settings. They are fields on one note, `@:/settings` (id `builtin:settings`), that the app keeps for itself:
// it is not listed in the Notes panel and is changed only in the Settings panel. The note holds everything that is
// applied: the theme picked, every color of its palette, and each font. Picking a theme copies its colors and fonts onto
// the note; changing one color or font after that changes only that field. A field the note lacks is the theme's.

import { invoke } from './bridge.js';
import { THEMES } from './themes.js';
import { DEFAULT_TITLE_SPACING, TITLE_SPACINGS } from './title-spacing.js';

export const SETTINGS_ID = 'builtin:settings';
export const SETTINGS_TITLE = '@:/settings';
export const THEME_KEY = 'theme';
export const SIDEBAR_ICON_KEY = 'ui.sidebar-icon-size';
/** How wide a note's text grows before it stops, in px; unset is `DEFAULT_TEXT_WIDTH`. */
export const TEXT_WIDTH_KEY = 'ui.text-width';
export const DEFAULT_TEXT_WIDTH = 1280;
/** `true`: a note's text is as wide as the view, whatever the text width says. */
export const TEXT_FULL_WIDTH_KEY = 'ui.text-full-width';
/** How a title is written around the Notes tree's mark: `tight` (a/b) or `spaced` (a / b). See title-spacing.js. */
export const TITLE_SPACING_KEY = 'ui.title-spacing';
/** What the window opens on: `journal`, today's journal (the default), or `blank`, a blank note. See note.js `land`. */
export const LANDING_KEY = 'ui.landing';
export const LANDINGS = ['journal', 'blank'];
/** The aurora's strength (0 to 100), speed and width (percentages of the normal pace and size); empty means the theme's. */
export const AURORA_KEY = 'ui.aurora';
export const AURORA_SPEED_KEY = 'ui.aurora-speed';
export const AURORA_WIDTH_KEY = 'ui.aurora-width';
export const DEFAULT_THEME = 'folio';
/** A color of the palette is kept as `color.<token>` and set as `--<token>`. */
export const COLOR_PREFIX = 'color.';

/** The palette as the Settings panel shows it: groups of tokens, each with a name a person would use. */
export const COLOR_GROUPS = [
  { label: 'Page', colors: [['bg-surface', 'Background'], ['bg-hatch', 'Sidebar and code'], ['text-main', 'Text'], ['text-muted', 'Secondary text']] },
  { label: 'Accent', colors: [['accent', 'Primary'], ['on-accent', 'Text on primary'], ['on-status', 'Text on a status color']] },
  { label: 'Lines', colors: [['border-strong', 'Strong border'], ['border-subtle', 'Border'], ['border-faint', 'Faint border']] },
  {
    label: 'Status',
    colors: [
      ['status-info', 'Info'], ['status-info-ink', 'Info text'], ['status-tip', 'Tip'], ['status-tip-ink', 'Tip text'],
      ['status-warn', 'Warning'], ['status-warn-ink', 'Warning text'], ['status-danger', 'Danger'], ['status-danger-ink', 'Danger text'],
      ['status-note', 'Note'], ['status-note-ink', 'Note text'],
    ],
  },
  {
    label: 'Code',
    colors: [
      ['syn-heading', 'Heading'], ['syn-keyword', 'Keyword'], ['syn-string', 'String'], ['syn-number', 'Number'], ['syn-tag', 'Tag'],
      ['syn-attr', 'Attribute'], ['syn-prop', 'Property'], ['syn-accent', 'Accent'], ['syn-comment', 'Comment'], ['syn-punct', 'Punctuation'],
    ],
  },
];

/** The three fonts: what each is for, and the custom properties it sets. */
export const FONT_ROLES = {
  system: { label: 'Interface', family: '--font-system', size: '--font-system-size', lineHeight: '--font-system-line-height', letterSpacing: '--font-system-letter-spacing', weight: '--font-system-weight' },
  baseline: { label: 'Reading', family: '--font-baseline', size: '--font-baseline-size', lineHeight: '--font-baseline-line-height', letterSpacing: '--font-baseline-letter-spacing', weight: '--font-baseline-weight' },
  mono: { label: 'Code', family: '--font-mono', size: '--font-mono-size', lineHeight: '--font-mono-line-height', letterSpacing: '--font-mono-letter-spacing', weight: '--font-mono-weight', smoothing: '--font-mono-smoothing' },
};
/** A font's settings, as the field after `font.<role>.` and the key in a theme's `fonts`. */
export const FONT_PROPS = [['family', 'family'], ['size', 'size'], ['line-height', 'lineHeight'], ['letter-spacing', 'letterSpacing'], ['weight', 'weight'], ['smoothing', 'smoothing']];
export const fontKey = (role, prop) => `font.${role}.${prop}`;

export function themeById(id) {
  return THEMES.find((t) => t.id === id) ?? THEMES.find((t) => t.id === DEFAULT_THEME);
}

/**
 * The theme a settings note names. An older vault named a theme note (`@:/ui/styles/nord`, in `ui.theme`); its last part
 * is the theme's id.
 */
export function themeIdOf(byKey) {
  const id = (byKey.get(THEME_KEY) || '').trim();
  if (THEMES.some((t) => t.id === id)) return id;
  const old = (byKey.get('ui.theme') || '').trim().split('/').pop();
  return THEMES.some((t) => t.id === old) ? old : DEFAULT_THEME;
}

function formatSize(raw) {
  const s = (raw ?? '').toString().trim();
  if (!s) return '';
  return /^-?\d*\.?\d+$/.test(s) ? `${s}px` : s;
}

/**
 * The fields a theme puts on the settings note when it is picked: its id and every color. Its fonts are not written: a
 * font follows the theme until you choose your own in Fonts, and a font you chose stays when the theme changes. A font
 * field that holds just what the theme it was set under says (as picking a theme once wrote them) is taken off, so that
 * font follows the new theme; `fields` is the settings note as it is.
 */
export function themeFields(theme, fields = []) {
  const byKey = new Map(fields.map((f) => [f.name, (f.text ?? '').toString().trim()]));
  const was = themeById(themeIdOf(byKey));
  const out = { [THEME_KEY]: theme.id };
  for (const [token, value] of Object.entries(theme.colors)) out[COLOR_PREFIX + token] = value;
  for (const role of Object.keys(FONT_ROLES)) {
    for (const [prop, key] of FONT_PROPS) {
      const name = fontKey(role, prop);
      if (byKey.has(name) && byKey.get(name) === (was.fonts[role]?.[key] ?? '').toString().trim()) out[name] = '';
    }
  }
  return out;
}

/** Back to the theme as it comes: its colors, and every font its own again. */
export function themeResetFields(theme) {
  const out = { [THEME_KEY]: theme.id };
  for (const [token, value] of Object.entries(theme.colors)) out[COLOR_PREFIX + token] = value;
  for (const role of Object.keys(FONT_ROLES)) for (const [prop] of FONT_PROPS) out[fontKey(role, prop)] = '';
  return out;
}

/**
 * Every custom property the settings ask for, `{ '--accent': '#b02f2b', ... }`, with what the theme says for what the
 * note does not hold. `scheme` is the theme's light or dark.
 */
export function settingsVars(fields = []) {
  const byKey = new Map(fields.map((f) => [f.name, (f.text ?? '').toString().trim()]));
  const theme = themeById(themeIdOf(byKey));
  const vars = { ...theme.vars };
  for (const [token, value] of Object.entries(theme.colors)) vars[`--${token}`] = byKey.get(COLOR_PREFIX + token) || value;
  for (const [role, props] of Object.entries(FONT_ROLES)) {
    const font = theme.fonts[role] ?? {};
    for (const [prop, key] of FONT_PROPS) {
      if (!props[key]) continue;
      let value = byKey.get(fontKey(role, prop)) || font[key] || '';
      if (key === 'size' || key === 'letterSpacing') value = formatSize(value);
      if (value) vars[props[key]] = value;
    }
  }
  vars['--font-sans'] = vars['--font-system'];
  vars['--font-monospace-default'] = vars['--font-mono'];
  const iconSize = formatSize(byKey.get(SIDEBAR_ICON_KEY));
  if (iconSize) vars['--sidebar-icon-size'] = iconSize;
  // the reading measure: the view's whole width, or the width asked for, or 1280px (a theme's own is narrower)
  vars['--measure'] = byKey.get(TEXT_FULL_WIDTH_KEY) === 'true' ? 'none' : formatSize(byKey.get(TEXT_WIDTH_KEY)) || `${DEFAULT_TEXT_WIDTH}px`;
  if (vars['--aurora-1']) {
    for (const [key, prop] of [[AURORA_KEY, '--aurora-strength'], [AURORA_SPEED_KEY, '--aurora-speed'], [AURORA_WIDTH_KEY, '--aurora-width']]) {
      const n = Number.parseFloat(byKey.get(key));
      if (Number.isFinite(n) && n >= 0) vars[prop] = String(n / 100);
    }
  }
  return { theme, vars };
}

let applied = [];
let spacing = DEFAULT_TITLE_SPACING;

/** How titles are written around the Notes tree's mark, as the settings last applied say. */
export function titleSpacing() {
  return spacing;
}

let landingOn = 'journal';

/** What the window opens on, and turns to when the day does: `journal` or `blank`. */
export function landing() {
  return landingOn;
}

const told = new Set();
/** Call `fn` with the settings each time they are applied here: a second pane has a page of its own to set. Gives what stops it. */
export function whenSettingsApplied(fn) {
  told.add(fn);
  return () => told.delete(fn);
}

/** Set what the settings ask for on the page, and take off what they no longer ask for. No fields is the default theme. */
export function applySettings(fields = []) {
  if (typeof document === 'undefined') return;
  const { theme, vars } = settingsVars(fields);
  const asked = fields.find((f) => f.name === TITLE_SPACING_KEY)?.text?.toString().trim();
  spacing = TITLE_SPACINGS.includes(asked) ? asked : DEFAULT_TITLE_SPACING;
  const lands = fields.find((f) => f.name === LANDING_KEY)?.text?.toString().trim();
  landingOn = LANDINGS.includes(lands) ? lands : 'journal';
  const style = document.documentElement.style;
  for (const name of applied) if (!(name in vars)) style.removeProperty(name);
  for (const [name, value] of Object.entries(vars)) style.setProperty(name, value);
  style.setProperty('color-scheme', theme.scheme);
  document.documentElement.dataset.scheme = theme.scheme;
  applied = Object.keys(vars);
  for (const fn of told) fn(fields);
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

/** Merge `updates` (`{ [key]: value }`) into an existing `fields` array, dropping empty entries. */
export function mergeSettingFields(existing = [], updates = {}) {
  const next = existing.map((f) => ({ name: f.name, text: f.text ?? '' }));
  for (const [key, raw] of Object.entries(updates)) {
    const val = (raw ?? '').toString().trim();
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

/** The settings note, or null when nothing has been set yet. */
export async function readSettings() {
  try {
    return await invoke('get_note', { id: SETTINGS_ID });
  } catch {
    return null;
  }
}

/** Read the settings and apply them. Returns the note, or null when there is none yet (the default theme is applied). */
export async function loadSettings() {
  const note = await readSettings();
  applySettings(note?.fields ?? []);
  return note;
}

/** Save `updates` onto the settings note (making it the first time) and apply them. */
export async function saveSettings(updates) {
  const current = await readSettings();
  const saved = await invoke('save_note', {
    note: {
      id: SETTINGS_ID,
      title: current?.title || SETTINGS_TITLE,
      content: '',
      content_type: current?.content_type || 'text/vnd.coqui',
      tags: [],
      fields: mergeSettingFields(current?.fields ?? [], updates),
    },
  });
  applySettings(saved.fields);
  return saved;
}
