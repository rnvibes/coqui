// Settings: the rail's gear. The sidebar is a menu of pages, and the page picked is shown in the main area, where the note
// was (as the calendar's is). Appearance's pages show the settings note (see settings.js) as controls; each change is saved
// to the note and applied at once. Chat's pages are in settings-models.js. Nothing here is a note of its own.

import { el } from './dom.js';
import { pageState } from './ui-store.js';
import { THEMES } from './themes.js';
import { createModels, stateBadge } from './settings-models.js';
import { performancePage } from './performance-page.js';
import {
  AURORA_KEY, AURORA_SPEED_KEY, AURORA_WIDTH_KEY, COLOR_GROUPS, COLOR_PREFIX, FONT_ROLES, SIDEBAR_ICON_KEY, TEXT_WIDTH_KEY, TEXT_FULL_WIDTH_KEY, DEFAULT_TEXT_WIDTH, TITLE_SPACING_KEY, LANDING_KEY,
  applySettings, fontKey, mergeSettingFields, readSettings, saveSettings, settingsVars, themeById, themeFields, themeIdOf, themeResetFields,
} from './settings.js';
import { DEFAULT_TITLE_SPACING } from './title-spacing.js';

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

/** The menu: a section to a part of the app, a page to a kind of setting. Each model is a page under Models. */
export const MENU = [
  { label: 'Appearance', pages: [['theme', 'Theme'], ['palette', 'Palette'], ['fonts', 'Fonts'], ['sidebar', 'Sidebar']] },
  { label: 'Chat', pages: [['new-chats', 'New chats'], ['models', 'Models']] },
  { label: 'Vault', pages: [['opening', 'Opening'], ['performance', 'Performance']] },
];
const PAGE_KEY = 'coqui.settings-page';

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
  if (title) s.append(el('h3', title));
  s.append(...children);
  return s;
}

/** A piece of a note, drawn with the note's own rules, to see the colors and fonts on. */
function preview() {
  const box = el('div', '', { className: 'settings-preview' });
  box.innerHTML = `<h1>A heading</h1>
<p>A paragraph to read, with <strong>strong words</strong>, <em>a stress</em>, <a href="#">a link to a note</a> and <code>some code</code> in it.</p>
<h2>A smaller heading</h2>
<ul><li>A list of things</li><li>and another</li></ul>
<blockquote>A quotation, set apart.</blockquote>
<pre><code>(define (greet name)
  (string-append "Hello, " name))</code></pre>
<aside class="ui-callout ui-callout-tip"><div class="ui-callout-title"><span class="ui-callout-icon">✓</span><strong>Tip</strong></div><div class="ui-callout-body"><p>A callout of each kind takes its status color.</p></div></aside>
<aside class="ui-callout ui-callout-warn"><div class="ui-callout-title"><span class="ui-callout-icon">⚠</span><strong>Warning</strong></div><div class="ui-callout-body"><p>And this one is a warning.</p></div></aside>`;
  box.addEventListener('click', (e) => e.preventDefault());
  return box;
}

/**
 * `call` asks the app, `setMessage` shows an error, `confirm` asks before a model is removed, `onAddModel` opens the model
 * setup, `showMain(node, { kind, title })` puts a page in the main area. Returns `{ root, refresh, show }`: `root` is the
 * menu, `refresh` reads the settings again and draws the menu and the page shown, `show(page)` shows a page.
 */
export function createSettingsPanel({ call, setMessage, confirm, onAddModel, showMain, onTitleSpacing }) {
  const root = el('nav', '', { className: 'settings-menu', ariaLabel: 'Settings' });
  let fields = [];
  let systemFonts = null;
  let chat = { models: [], defaults: null, inherited: [] };
  let shownEl = null;
  let current = 'theme';
  current = pageState.get(PAGE_KEY, 'theme') || 'theme';

  const models = createModels({ call, setMessage, confirm: confirm ?? (async () => false), onAddModel, go: (page) => void show(page) });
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
  const preview_ = (updates) => applySettings(mergeSettingFields(fields, updates));

  function range(key, lo, hi, step, fallback, unit) {
    const input = el('input', '', { type: 'range', min: lo, max: hi, step });
    input.dataset.setting = key;
    const shown = el('output', '', { className: 'settings-value' });
    input.value = value(key) || fallback;
    shown.textContent = value(key) ? `${input.value}${unit}` : 'default';
    input.addEventListener('input', () => {
      preview_({ [key]: input.value });
      shown.textContent = `${input.value}${unit}`;
    });
    input.addEventListener('change', () => void save({ [key]: input.value }));
    const box = el('span', '', { className: 'settings-range' });
    box.append(input, shown);
    return box;
  }

  /** A setting that is on (`true`) or off (unset). `onToggle(on)` runs as it is changed, before it is saved. */
  function toggle(key, onToggle = () => {}) {
    const input = el('input', '', { type: 'checkbox' });
    input.dataset.setting = key;
    input.checked = value(key) === 'true';
    input.addEventListener('change', () => {
      onToggle(input.checked);
      void save({ [key]: input.checked ? 'true' : '' });
    });
    return input;
  }

  function text(key, placeholder) {
    const input = el('input', '', { type: 'text', placeholder, className: 'settings-text' });
    input.value = value(key);
    input.dataset.setting = key;
    input.addEventListener('change', () => void save({ [key]: input.value }));
    return input;
  }

  function fontSection(role, props, theme) {
    const presets = role === 'mono' ? MONO : SANS;
    const generic = role === 'mono' ? 'monospace' : 'sans-serif';
    const installed = (systemFonts ?? []).map((name) => [`"${name}", ${generic}`, name]);
    const family = select([...presets, ...installed], value(fontKey(role, 'family')) || theme.fonts[role]?.family || '');
    family.dataset.setting = fontKey(role, 'family');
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
    // how wide a note's text may grow: unset, 1280px; Full width, as wide as the view, and the slider has no say
    if (role === 'baseline') {
      const width = range(TEXT_WIDTH_KEY, 480, 1600, 16, String(DEFAULT_TEXT_WIDTH), 'px');
      const slider = width.querySelector('input');
      slider.disabled = value(TEXT_FULL_WIDTH_KEY) === 'true';
      rows.push(row('Text width', width), row('Full width', toggle(TEXT_FULL_WIDTH_KEY, (on) => (slider.disabled = on))));
    }
    if (props.smoothing) {
      const smooth = select(SMOOTHING, value(fontKey(role, 'smoothing')));
      smooth.addEventListener('change', () => void save({ [fontKey(role, 'smoothing')]: smooth.value }));
      rows.push(row('Smoothing', smooth));
    }
    return section(props.label, ...rows);
  }

  function colorRow(token, label, vars) {
    const key = COLOR_PREFIX + token;
    const input = el('input', '', { type: 'color' });
    input.value = hex6(value(key) || vars[`--${token}`]);
    input.dataset.color = token;
    input.addEventListener('input', () => preview_({ [key]: input.value }));
    input.addEventListener('change', () => void save({ [key]: input.value }));
    return row(label, input);
  }

  /** Beside a page's controls, a piece of a note to see them on. */
  const withPreview = (...controls) => {
    const grid = el('div', '', { className: 'settings-with-preview' });
    const left = el('div', '', { className: 'settings-controls' });
    left.append(...controls);
    grid.append(left, preview());
    return [grid];
  };

  const theme = () => themeById(themeIdOf(new Map(fields.map((f) => [f.name, f.text]))));

  /** What each page holds: its controls, as nodes. */
  const PAGES = {
    // how this vault grows and how long things take in it (performance-page.js)
    performance: () => [performancePage({ call })],
    // what the window opens on, and turns to at midnight (note.js `land`)
    opening: () => {
      const pick = select([['journal', 'Today’s journal'], ['blank', 'A blank note']], value(LANDING_KEY) || 'journal');
      pick.dataset.setting = LANDING_KEY;
      pick.addEventListener('change', () => void save({ [LANDING_KEY]: pick.value }));
      return [
        section('', row('Opens on', pick)),
        el('p', 'Today’s journal is where the window opens, and where it turns to when the day does. A day nobody wrote in is never kept, so it leaves nothing behind.', { className: 'settings-hint' }),
      ];
    },
    theme: () => {
      const t = theme();
      const pick = select(THEMES.map((x) => [x.id, `${x.label}${x.scheme === 'dark' ? ' (dark)' : ''}`]), t.id);
      pick.dataset.setting = 'theme';
      pick.addEventListener('change', async () => {
        await save(themeFields(themeById(pick.value), fields));
        draw();
      });
      const reset = el('button', 'Reset colors and fonts', { type: 'button', className: 'settings-reset' });
      reset.addEventListener('click', async () => {
        await save(themeResetFields(t));
        draw();
      });
      return withPreview(
        el('p', 'A theme is a palette, and three fonts for as long as you keep its own. Picking one sets its colors; a font you chose in Fonts stays. Palette and Fonts change one at a time.', { className: 'settings-hint' }),
        section('', row('Theme', pick), reset),
      );
    },
    palette: () => {
      const { vars } = settingsVars(fields);
      return withPreview(...COLOR_GROUPS.map((g) => section(g.label, ...g.colors.map(([token, label]) => colorRow(token, label, vars)))));
    },
    fonts: () => withPreview(...Object.entries(FONT_ROLES).map(([role, props]) => fontSection(role, props, theme()))),
    sidebar: () => {
      const { vars } = settingsVars(fields);
      const rows = [row('Icon size', range(SIDEBAR_ICON_KEY, 12, 48, 1, '16', 'px'))];
      const out = [section('Rail', ...rows)];
      // how titles are written around the Notes tree's mark; picking one cleans the titles, after asking (note.js)
      const spacing = select([['tight', 'Tight: a/b'], ['spaced', 'Spaced: a / b']], value(TITLE_SPACING_KEY) || DEFAULT_TITLE_SPACING);
      spacing.dataset.setting = TITLE_SPACING_KEY;
      spacing.addEventListener('change', async () => {
        await save({ [TITLE_SPACING_KEY]: spacing.value });
        onTitleSpacing?.();
      });
      out.push(
        section(
          'Notes tree',
          row('Title spacing', spacing, 'With / or - as the tree’s mark, titles are written this way'),
        ),
      );
      if (vars['--aurora-1']) {
        out.push(
          section(
            'Aurora',
            row('Strength', range(AURORA_KEY, 0, 100, 5, '40', '%')),
            row('Speed', range(AURORA_SPEED_KEY, 25, 300, 5, '100', '%')),
            row('Width', range(AURORA_WIDTH_KEY, 25, 400, 5, '100', '%')),
          ),
        );
      } else {
        out.push(el('p', 'A dark theme has an aurora along the sidebar’s edge, set here.', { className: 'settings-hint' }));
      }
      return out;
    },
    'new-chats': () => models.defaultsPage(chat),
    models: () => models.listPage(chat),
  };

  /** Its section and its name: `['Chat', 'Gemma']`. */
  function titleOf(page) {
    if (page.startsWith('model:')) {
      const m = chat.models.find((x) => `model:${x.note.id}` === page);
      return ['Chat', 'Models', m?.note.title ?? 'A model'];
    }
    for (const s of MENU) for (const [id, label] of s.pages) if (id === page) return [s.label, label];
    return ['Settings'];
  }

  function drawMenu() {
    const item = (page, label, extra) => {
      const b = el('button', label, { type: 'button', className: 'settings-menu-item' });
      b.dataset.settingsPage = page;
      if (page === current) b.setAttribute('aria-current', 'page');
      if (extra) b.append(extra);
      b.addEventListener('click', () => void show(page));
      return b;
    };
    const parts = [el('h2', 'Settings', { className: 'settings-title' })];
    for (const s of MENU) {
      const group = el('div', '', { className: 'settings-menu-group' });
      group.append(el('h3', s.label));
      for (const [id, label] of s.pages) {
        group.append(item(id, label));
        if (id === 'models') {
          for (const m of chat.models) {
            const sub = item(`model:${m.note.id}`, m.note.title, stateBadge(m));
            sub.classList.add('settings-menu-sub');
            group.append(sub);
          }
        }
      }
      parts.push(group);
    }
    root.replaceChildren(...parts);
  }

  /** Draw the page shown again, in the main area. */
  function draw() {
    const build = current.startsWith('model:') ? () => models.modelPage(chat, current.slice('model:'.length)) : PAGES[current] ?? PAGES.theme;
    const trail = titleOf(current);
    const page = el('div', '', { className: 'settings-page' });
    page.dataset.settingsPage = current;
    const crumbs = el('p', trail.slice(0, -1).join(' › '), { className: 'settings-crumbs' });
    page.append(crumbs, el('h1', trail.at(-1), { className: 'settings-page-title' }), ...build());
    shownEl = page;
    showMain?.(page, { kind: 'settings', title: trail.join(' › ') });
  }

  async function read() {
    if (systemFonts === null) {
      systemFonts = [];
      call('system_fonts').then((list) => {
        systemFonts = Array.isArray(list) ? list : [];
        if (systemFonts.length && current === 'fonts' && shownEl?.isConnected) draw();
      }, () => {});
    }
    const [settings, chatData] = await Promise.all([readSettings().catch(() => null), models.load()]);
    fields = settings?.fields ?? [];
    chat = chatData;
    if (current.startsWith('model:') && !chat.models.some((m) => `model:${m.note.id}` === current)) current = 'models';
  }

  /** Show `page` in the main area, and mark it in the menu. */
  async function show(page = current) {
    current = page;
    pageState.set(PAGE_KEY, page);
    await read();
    drawMenu();
    draw();
  }

  /** Read again and draw the menu; the page too, if it is the one in the main area. */
  async function refresh() {
    await read();
    drawMenu();
    if (shownEl?.isConnected) draw();
  }

  return { root, refresh, show, get page() { return current; } };
}
