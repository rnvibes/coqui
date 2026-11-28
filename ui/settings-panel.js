// The Settings panel: the rail's gear. It shows the settings note (see settings.js) as controls; each change is saved to
// the note and applied at once. Nothing here is a note of its own.

import { el } from './dom.js';
import { createModelsSection } from './settings-models.js';
import { THEMES } from './themes.js';
import {
  AURORA_KEY, AURORA_SPEED_KEY, AURORA_WIDTH_KEY, COLOR_GROUPS, COLOR_PREFIX, FONT_ROLES, SIDEBAR_ICON_KEY,
  applySettings, fontKey, mergeSettingFields, readSettings, saveSettings, settingsVars, themeById, themeFields, themeIdOf,
} from './settings.js';

const SANS = [
  ['system-ui, -apple-system, "Segoe UI", sans-serif', 'System UI'],
  ['Inter, system-ui, sans-serif', 'Inter'],
  ['"Barlow Semi Condensed", system-ui, sans-serif', 'Barlow Semi Condensed'],
  ['"Helvetica Neue", Arial, sans-serif', 'Helvetica Neue'],
  ['Charter, "Iowan Old Style", Georgia, serif', 'Charter'],
  ['Georgia, serif', 'Georgia'],
  ['"Times New Roman", serif', 'Times New Roman'],
];
const MONO = [
  ['ui-monospace, monospace', 'System Monospace'],
  ['"SF Mono", Menlo, monospace', 'SF Mono'],
  ['Menlo, monospace', 'Menlo'],
  ['"JetBrains Mono", monospace', 'JetBrains Mono'],
  ['"Fira Code", monospace', 'Fira Code'],
  ['Consolas, monospace', 'Consolas'],
];
const WEIGHTS = [['', 'Regular'], ['300', '300 Light'], ['400', '400 Regular'], ['500', '500 Medium'], ['600', '600 SemiBold'], ['700', '700 Bold']];
const SMOOTHING = [['', 'Automatic'], ['antialiased', 'Antialiased'], ['none', 'Aliased']];

/** `#abc` as `#aabbcc`, which a color input needs; anything that is not a hex color is black. */
export function hex6(value) {
  const v = (value || '').trim();
  if (/^#[0-9a-f]{6}$/i.test(v)) return v.toLowerCase();
  if (/^#[0-9a-f]{3}$/i.test(v)) return `#${[...v.slice(1)].map((c) => c + c).join('')}`.toLowerCase();
  if (/^#[0-9a-f]{8}$/i.test(v)) return v.slice(0, 7).toLowerCase();
  return '#000000';
}

function select(options, value) {
  const s = el('select');
  for (const [v, label] of options) s.append(el('option', label, { value: v }));
  if (value && !options.some(([v]) => v === value)) s.append(el('option', value, { value }));
  s.value = value ?? '';
  return s;
}

function row(label, control, hint) {
  const r = el('label', '', { className: 'settings-row' });
  r.append(el('span', label, { className: 'settings-label' }), control);
  if (hint) r.append(el('span', hint, { className: 'settings-hint' }));
  return r;
}

function section(title, ...children) {
  const s = el('section', '', { className: 'settings-section' });
  s.append(el('h3', title), ...children);
  return s;
}

/**
 * `call` asks the app, `setMessage` shows an error, `confirm` asks before a model is removed, `onAddModel` opens the model
 * setup. Returns `{ root, refresh }`; `refresh` reads the note again and draws
 * the controls as it says.
 */
export function createSettingsPanel({ call, setMessage, confirm, onAddModel }) {
  const root = el('div', '', { className: 'settings-panel' });
  const models = createModelsSection({ call, setMessage, confirm: confirm ?? (async () => false), onAddModel });
  let fields = [];
  let systemFonts = null;

  const value = (key) => (fields.find((f) => f.name === key)?.text ?? '').toString();

  async function save(updates) {
    fields = mergeSettingFields(fields, updates);
    applySettings(fields);
    try {
      fields = (await saveSettings(updates)).fields;
    } catch (e) {
      setMessage?.(String(e));
    }
  }

  /** Show a change on the page as it is dragged, before it is saved. */
  const preview = (updates) => applySettings(mergeSettingFields(fields, updates));

  function range(key, lo, hi, step, fallback, unit) {
    const input = el('input', '', { type: 'range', min: lo, max: hi, step });
    const shown = el('output', '', { className: 'settings-value' });
    const paint = () => (shown.textContent = value(key) ? `${input.value}${unit}` : 'default');
    input.value = value(key) || fallback;
    input.addEventListener('input', () => {
      preview({ [key]: input.value });
      shown.textContent = `${input.value}${unit}`;
    });
    input.addEventListener('change', () => void save({ [key]: input.value }));
    paint();
    const box = el('span', '', { className: 'settings-range' });
    box.append(input, shown);
    return box;
  }

  function text(key, placeholder) {
    const input = el('input', '', { type: 'text', placeholder, className: 'settings-text' });
    input.value = value(key);
    input.addEventListener('change', () => void save({ [key]: input.value }));
    return input;
  }

  function fontSection(role, props, theme) {
    const presets = role === 'mono' ? MONO : SANS;
    const generic = role === 'mono' ? 'monospace' : 'sans-serif';
    const installed = (systemFonts ?? []).map((name) => [`"${name}", ${generic}`, name]);
    const family = select([...presets, ...installed], value(fontKey(role, 'family')) || theme.fonts[role]?.family || '');
    family.addEventListener('change', () => void save({ [fontKey(role, 'family')]: family.value }));
    const weight = select(WEIGHTS, value(fontKey(role, 'weight')));
    weight.addEventListener('change', () => void save({ [fontKey(role, 'weight')]: weight.value }));
    const rows = [
      row('Font', family),
      row('Size', text(fontKey(role, 'size'), theme.fonts[role]?.size || '')),
      row('Line height', text(fontKey(role, 'line-height'), theme.fonts[role]?.lineHeight || '')),
      row('Letter spacing', text(fontKey(role, 'letter-spacing'), '0')),
      row('Weight', weight),
    ];
    if (props.smoothing) {
      const smooth = select(SMOOTHING, value(fontKey(role, 'smoothing')));
      smooth.addEventListener('change', () => void save({ [fontKey(role, 'smoothing')]: smooth.value }));
      rows.push(row('Smoothing', smooth));
    }
    return section(`${props.label} font`, ...rows);
  }

  function colorRow(token, label, vars) {
    const key = COLOR_PREFIX + token;
    const input = el('input', '', { type: 'color' });
    input.value = hex6(value(key) || vars[`--${token}`]);
    input.dataset.color = token;
    input.addEventListener('input', () => preview({ [key]: input.value }));
    input.addEventListener('change', () => void save({ [key]: input.value }));
    return row(label, input);
  }

  function draw() {
    const byKey = new Map(fields.map((f) => [f.name, f.text]));
    const theme = themeById(themeIdOf(byKey));
    const { vars } = settingsVars(fields);

    const themeSelect = select(THEMES.map((t) => [t.id, `${t.label}${t.scheme === 'dark' ? ' (dark)' : ''}`]), theme.id);
    themeSelect.dataset.setting = 'theme';
    themeSelect.addEventListener('change', async () => {
      await save(themeFields(themeById(themeSelect.value)));
      draw();
    });
    const reset = el('button', 'Reset colors and fonts', { type: 'button', className: 'settings-reset' });
    reset.addEventListener('click', async () => {
      await save(themeFields(theme));
      draw();
    });

    const appearance = [row('Theme', themeSelect), row('Sidebar icons', range(SIDEBAR_ICON_KEY, 12, 48, 1, '16', 'px'))];
    if (vars['--aurora-1']) {
      appearance.push(
        row('Aurora strength', range(AURORA_KEY, 0, 100, 5, '40', '%')),
        row('Aurora speed', range(AURORA_SPEED_KEY, 25, 300, 5, '100', '%')),
        row('Aurora width', range(AURORA_WIDTH_KEY, 25, 400, 5, '100', '%')),
      );
    }
    appearance.push(reset);

    const fonts = Object.entries(FONT_ROLES).map(([role, props]) => fontSection(role, props, theme));
    const colors = COLOR_GROUPS.map((g) => section(`${g.label} colors`, ...g.colors.map(([token, label]) => colorRow(token, label, vars))));

    root.replaceChildren(el('h2', 'Settings', { className: 'settings-title' }), section('Appearance', ...appearance), ...fonts, ...colors, models.root);
  }

  async function refresh() {
    if (systemFonts === null) {
      systemFonts = [];
      call('system_fonts').then((list) => {
        systemFonts = Array.isArray(list) ? list : [];
        if (systemFonts.length) draw();
      }, () => {});
    }
    fields = (await readSettings())?.fields ?? [];
    draw();
    await models.refresh();
  }

  return { root, refresh, refreshModels: () => models.refresh() };
}
