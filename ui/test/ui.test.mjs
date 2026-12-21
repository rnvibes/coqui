import test from 'node:test';
import assert from 'node:assert/strict';
import { INLINE_FORMATS, INLINE_WIDGETS, BLOCK_WIDGETS, applyWidget, formatTitle, isActive, toggleInline, widgetTitle } from '../inline-format.js';
import { modelineText, tokensText, countWords, scrollPercent, scrollLabel, chatTokenStats, formatTokens, mcpNotice } from '../modeline.js';
import { DoubleEsc } from '../double-esc.js';
import { minimalChange, lineChanges } from '../prettify.js';
import { taskOf } from '../bound-value.js';
import { renderMath, MATH_OPTIONS } from '../math.js';
import { isBlankDraft } from '../draft.js';
import { bindingOf } from '../bound-value.js';
import { setContentTypes, noteType, contentTypes, isMarkupType } from '../content-types.js';

const fmt = (id) => INLINE_FORMATS.find((f) => f.id === id);
const apply = (text, r) => {
  // changes all refer to the original text; apply from the end
  let out = text;
  for (const c of [...r.changes].sort((a, b) => b.from - a.from)) out = out.slice(0, c.from) + c.insert + out.slice(c.to);
  return out;
};

test('wraps a selection and takes the markers off again', () => {
  const text = 'a word here';
  const on = toggleInline(text, 2, 6, fmt('bold'));
  assert.equal(apply(text, on), 'a **word** here');
  assert.deepEqual(on.selection, { anchor: 4, head: 8 });
  const wrapped = 'a **word** here';
  assert.ok(isActive(wrapped, 4, 8, fmt('bold')));
  assert.equal(apply(wrapped, toggleInline(wrapped, 4, 8, fmt('bold'))), 'a word here');
});

test('takes markers off when they are inside the selection', () => {
  const text = 'a **word** here';
  assert.equal(apply(text, toggleInline(text, 2, 10, fmt('bold'))), 'a word here');
});

test('every format uses its own markers; an empty selection leaves the cursor between', () => {
  assert.deepEqual(INLINE_FORMATS.map((f) => f.open), ['**', '_', '__', '~', '`', '<small>', '<mark>', '<sub>', '<sup>', '<ins>']);
  const r = toggleInline('ab', 1, 1, fmt('italic'));
  assert.equal(apply('ab', r), 'a__b');
  assert.deepEqual(r.selection, { anchor: 2, head: 2 });
});

test('italic is not read as active inside an underline', () => {
  const text = 'a __word__ here';
  assert.equal(isActive(text, 4, 8, fmt('italic')), false);
  assert.ok(isActive(text, 4, 8, fmt('underline')));
});

test('the modeline shows mode, title, tags and scratch on the left', () => {
  const v = modelineText({ mode: 'view', title: 'Diazepam', tags: ['drug'], scratch: true, words: 1, scroll: 'Top' });
  assert.equal(v.left, 'VIEW ▸ Diazepam ▸ drug ▸ scratch');
  assert.equal(v.right, '1 word ◂ Top');
  const e = modelineText({ mode: 'insert', title: '', words: 163, line: 1, col: 2, lines: 22 });
  assert.equal(e.left, 'INSERT ▸ Untitled Note');
  assert.equal(e.right, '163 words ◂ Ln 1, Col 2 ◂ Top');
  assert.ok(modelineText({ mode: 'visual line' }).left.startsWith('V-LINE'));
  const chat = modelineText({ mode: 'view', title: 'Chat', tags: ['llm'], words: 1183, scroll: 'Bot' });
  assert.equal(chat.right, '1183 words ◂ Bot');
  assert.equal(tokensText({ note: 12400, think: 4000 }), 'note(12K tok) think(4K tok)');
  assert.equal(formatTokens(950), '950');
  assert.equal(formatTokens(1500), '1.5K');
  const stats = chatTokenStats('Hello world\n<thought>thinking hard here</thought>\nReply text');
  assert.ok(stats.note > 0 && stats.think > 0);
});

test('word counts and scroll labels', () => {
  assert.equal(countWords('  one two\nthree '), 3);
  assert.equal(countWords(''), 0);
  assert.equal(scrollPercent(1, 1), 'All');
  assert.equal(scrollPercent(5, 10), '44%');
  assert.equal(scrollLabel(0, 500, 500), 'All');
  assert.equal(scrollLabel(0, 1000, 500), 'Top');
  assert.equal(scrollLabel(500, 1000, 500), 'Bot');
});

test('Esc Esc is a double click: a second Esc inside the window', () => {
  let t = 0;
  const esc = new DoubleEsc(400, () => t);
  t = 1000;
  assert.equal(esc.press(), false);
  t = 1300;
  assert.equal(esc.press(), true);
  // the double was consumed: the next Esc starts over
  t = 1350;
  assert.equal(esc.press(), false);
});

test('a slow second Esc is just a first one', () => {
  let t = 0;
  const esc = new DoubleEsc(400, () => t);
  t = 1000;
  assert.equal(esc.press(), false);
  t = 1500;
  assert.equal(esc.press(), false);
  t = 1700;
  assert.equal(esc.press(), true);
});

test('a promised note with only its title is still blank, so backing out leaves no row', () => {
  const draft = { title: 'Dose table', content: '', tags: [], fields: [] };
  assert.equal(isBlankDraft(draft, 'Dose table'), true);
  assert.equal(isBlankDraft({ ...draft, content: 'x' }, 'Dose table'), false);
  assert.equal(isBlankDraft({ ...draft, tags: ['t'] }, 'Dose table'), false);
  // a title the writer typed is not the promise
  assert.equal(isBlankDraft({ ...draft, title: 'Other' }, 'Dose table'), false);
  assert.equal(isBlankDraft(draft, null), false);
});

test('the content types are what the backend said', () => {
  setContentTypes({ default: 'a/x', types: [['a/x', 'A'], ['b/y', 'B']], markup: ['a/x'] });
  assert.equal(noteType(), 'a/x');
  assert.deepEqual(contentTypes(), [['a/x', 'A'], ['b/y', 'B']]);
  assert.ok(isMarkupType('a/x'));
  assert.ok(!isMarkupType('b/y'));
});

test('a bound control says what it is bound to', () => {
  assert.deepEqual(bindingOf({ bind: 'fields.dose', note: 'abc' }), { prop: 'fields.dose', noteId: 'abc' });
  assert.equal(bindingOf({ bind: 'title' }), null);
  assert.equal(bindingOf({}), null);
});

test('prettify applies as the smallest single change', () => {
  assert.equal(minimalChange('same', 'same'), null);
  const apply = (a, c) => a.slice(0, c.from) + c.insert + a.slice(c.to);
  const cases = [
    ['(map (lambda (x) x) xs)', '(map (λ (x) x) xs)'],
    ['(map (λ (x) x) xs)', '(map (lambda (x) x) xs)'],
    ['a lambda b lambda c', 'a λ b λ c'],
    ['', 'x'],
    ['x', ''],
    ['aaa', 'aa'],
  ];
  for (const [a, b] of cases) assert.equal(apply(a, minimalChange(a, b)), b, `${a} -> ${b}`);
  // one change: from the first difference to the last
  assert.deepEqual(minimalChange('(lambda (x) x)', '(λ (x) x)'), { from: 1, to: 7, insert: 'λ' });
});

test('the formatter applies as one change for each line that differs', () => {
  const apply = (text, changes) => [...changes].sort((x, y) => y.from - x.from).reduce((t, c) => t.slice(0, c.from) + c.insert + t.slice(c.to), text);
  assert.deepEqual(lineChanges('same\ntext', 'same\ntext'), []);
  const before = 'intro\n| a | b |\n|---|---|\n| 1 | 22 |\noutro (lambda)';
  const after = 'intro\n| a | b  |\n|---|----|\n| 1 | 22 |\noutro (λ)';
  const changes = lineChanges(before, after);
  assert.equal(changes.length, 3, 'the lines that did not change are not touched');
  assert.equal(apply(before, changes), after);
  // a different number of lines is one change for all of it
  assert.equal(apply('a\nb', lineChanges('a\nb', 'a\nb\nc')), 'a\nb\nc');
});

test('a task box says which note and where; a box with no note cannot be ticked', () => {
  assert.deepEqual(taskOf({ taskAt: '12', taskNote: 'n1' }), { noteId: 'n1', at: 12 });
  assert.equal(taskOf({ taskAt: '12' }), null, 'no note to change');
  assert.deepEqual(taskOf({ taskAt: '12', taskNote: 'n1', taskField: '09:31' }), { noteId: 'n1', at: 12, field: '09:31' }, 'a box in a field says which');
  assert.equal(taskOf({ taskNote: 'n1' }), null, 'no place in it');
  assert.equal(taskOf({ taskAt: 'x', taskNote: 'n1' }), null);
  assert.equal(taskOf({ taskAt: '-1', taskNote: 'n1' }), null);
  assert.equal(taskOf({ bind: 'dose', note: 'n1' }), null, 'a bound input is not a task box');
  assert.equal(taskOf(undefined), null);
});

test('math elements are set by KaTeX: a div as a display equation, a span inline', () => {
  const el = (tagName, math) => ({ tagName, dataset: { math }, classList: { add() {} } });
  const [inline, display] = [el('SPAN', 'x^2'), el('DIV', 'y')];
  const root = { querySelectorAll: (sel) => (sel === '.math[data-math]' ? [inline, display] : []) };
  const calls = [];
  renderMath(root, (tex, element, options) => calls.push([tex, element, options]));
  assert.equal(calls.length, 2);
  assert.deepEqual(calls[0].slice(0, 2), ['x^2', inline]);
  assert.equal(calls[0][2].displayMode, false);
  assert.equal(calls[1][2].displayMode, true);
  assert.equal(calls[0][2].trust, false, 'nothing that follows links or loads files');
  assert.equal(MATH_OPTIONS.throwOnError, true);
});

test('bad TeX leaves the TeX showing, marked, with the reason', () => {
  const classes = [];
  const bad = { tagName: 'SPAN', dataset: { math: '\\frac{' }, classList: { add: (c) => classes.push(c) }, title: '' };
  const root = { querySelectorAll: () => [bad] };
  renderMath(root, () => {
    throw new Error('KaTeX parse error: unexpected end');
  });
  assert.deepEqual(classes, ['math-error']);
  assert.match(bad.title, /parse error/);
});

test('the toolbar has each inline format once, and the tag formats wrap and unwrap like the marks', () => {
  assert.equal(new Set(INLINE_FORMATS.map((f) => f.id)).size, INLINE_FORMATS.length);
  assert.ok(INLINE_FORMATS.every((f) => f.icon.startsWith('ph-') && f.title));
  // the tags that the marks already write are not repeated
  assert.ok(!INLINE_FORMATS.some((f) => ['<strong>', '<em>', '<del>'].includes(f.open)));
  for (const id of ['small', 'mark', 'sub', 'sup', 'ins']) {
    const f = fmt(id);
    const wrapped = apply('a word here', toggleInline('a word here', 2, 6, f));
    assert.equal(wrapped, `a ${f.open}word${f.close} here`, id);
    assert.equal(apply(wrapped, toggleInline(wrapped, 2 + f.open.length, 6 + f.open.length, f)), 'a word here', id);
  }
  assert.equal(formatTitle(fmt('bold')), 'Bold (**…**, Cmd+B)');
  assert.equal(formatTitle(fmt('mark')), 'Highlight (<mark>…</mark>)');
});

test('block widgets wrap whole lines or insert on a line of their own', () => {
  const w = (id) => BLOCK_WIDGETS.find((x) => x.id === id);
  const all = [...INLINE_FORMATS, ...INLINE_WIDGETS, ...BLOCK_WIDGETS];
  assert.equal(new Set(all.map((f) => f.id)).size, all.length);
  assert.ok(all.every((f) => f.icon.startsWith('ph-') && f.title));
  // the inline widgets wrap and unwrap like the tag formats
  for (const f of INLINE_WIDGETS) {
    const wrapped = apply('a word here', toggleInline('a word here', 2, 6, f));
    assert.equal(wrapped, `a ${f.open}word${f.close} here`, f.id);
    assert.equal(apply(wrapped, toggleInline(wrapped, 2 + f.open.length, 6 + f.open.length, f)), 'a word here', f.id);
  }
  // a wrap takes the whole lines the selection touches
  const src = 'before\nsay this\nand this\nafter';
  assert.equal(apply(src, applyWidget(src, 9, 18, w('well'))), 'before\n<well>\nsay this\nand this\n</well>\nafter');
  assert.equal(apply('x', applyWidget('x', 0, 0, w('callout'))), '<callout type="info" title="">\nx\n</callout>');
  // an insert with text beside it gets lines of its own; an inline one stays in the line
  assert.equal(apply('ab', applyWidget('ab', 1, 1, w('toc'))), 'a\n<toc/>\nb');
  assert.equal(apply('', applyWidget('', 0, 0, w('backlinks'))), '<backlinks/>');
  assert.equal(apply('Done: ', applyWidget('Done: ', 6, 6, w('progress'))), 'Done: <progress value="" max="100"/>');
  const cols = applyWidget('hi', 0, 2, w('columns'));
  assert.equal(apply('hi', cols), '<columns>\n<col>\nhi\n</col>\n<col>\n\n</col>\n</columns>');
  assert.equal(widgetTitle(w('well')), 'Well (<well>…</well>)');
});

import { pathBeingTyped } from '../path-complete.js';

test('a media path being typed is found at the end of the line, and nowhere else', () => {
  assert.equal(pathBeingTyped('<image path="/Users/me/Pi'), '/Users/me/Pi');
  assert.equal(pathBeingTyped("text <video width=\"3\" path='~/Mov"), '~/Mov');
  assert.equal(pathBeingTyped('<audio path="'), '');
  assert.equal(pathBeingTyped('<image path="/a.png" alt="x'), null, 'the path is closed');
  assert.equal(pathBeingTyped('<link path="/a'), null, 'not a media tag');
  assert.equal(pathBeingTyped('<image src="/a'), null);
  assert.equal(pathBeingTyped('plain /Users/me'), null);
});

test('an untitled note is blank until it has something in it', async () => {
  const { isBlankDraft } = await import('../draft.js');
  const note = (title, content = '') => ({ title, content, tags: [], fields: [] });
  assert.equal(isBlankDraft(note(''), null), true);
  assert.equal(isBlankDraft(note('  '), null), true);
  assert.equal(isBlankDraft(note('', 'draft'), null), false);
  assert.equal(isBlankDraft(note('Gohan'), null), false);
});

test('settings fields merge, update, and clear cleanly while preserving other fields', async () => {
  const { mergeSettingFields } = await import('../settings.js');
  const init = [{ name: 'other.pref', text: 'keep' }, { name: 'font.system', text: 'Inter' }];
  const updated = mergeSettingFields(init, { 'font.system': '', 'font.baseline': 'Georgia, serif', 'font.mono': 'JetBrains Mono' });
  assert.deepEqual(updated, [
    { name: 'other.pref', text: 'keep' },
    { name: 'font.baseline', text: 'Georgia, serif' },
    { name: 'font.mono', text: 'JetBrains Mono' },
  ]);
});

test('a note\'s text is 1280px wide unless a width is set, and as wide as the view with Full width', async () => {
  const { settingsVars } = await import('../settings.js');
  assert.equal(settingsVars([]).vars['--measure'], '1280px');
  assert.equal(settingsVars([{ name: 'ui.text-width', text: '720' }]).vars['--measure'], '720px');
  assert.equal(settingsVars([{ name: 'ui.text-width', text: '720' }, { name: 'ui.text-full-width', text: 'true' }]).vars['--measure'], 'none');
  assert.equal(settingsVars([{ name: 'ui.text-full-width', text: '' }]).vars['--measure'], '1280px');
});

test('a font you chose stays when the theme changes; one the theme wrote follows the new theme; reset gives the theme all of it', async () => {
  const { settingsVars, themeFields, themeResetFields, themeById, mergeSettingFields } = await import('../settings.js');
  const [nord, dracula] = [themeById('nord'), themeById('dracula')];
  // a vault where picking Nord once wrote its fonts, and then the reading font was changed
  let fields = mergeSettingFields([], { theme: 'nord', 'font.system.family': nord.fonts.system.family, 'font.mono.family': nord.fonts.mono.family, 'font.baseline.family': 'Charter, serif' });
  fields = mergeSettingFields(fields, themeFields(dracula, fields));
  const { vars } = settingsVars(fields);
  assert.equal(vars['--accent'], dracula.colors.accent);
  assert.equal(vars['--font-baseline'], 'Charter, serif');
  assert.equal(vars['--font-mono'], dracula.fonts.mono.family);
  assert.ok(!fields.some((f) => f.name === 'font.mono.family'), 'the theme’s own font is taken off the note');
  fields = mergeSettingFields(fields, themeResetFields(dracula));
  assert.equal(settingsVars(fields).vars['--font-baseline'], dracula.fonts.baseline.family);
  assert.ok(!fields.some((f) => f.name.startsWith('font.')));
});

test('settings are the theme picked, its palette and fonts, with what the note lacks taken from the theme', async () => {
  const { settingsVars, themeFields, themeById, themeIdOf, firstFontName, FONT_ROLES, DEFAULT_THEME } = await import('../settings.js');
  const { THEMES } = await import('../themes.js');
  assert.deepEqual(Object.keys(FONT_ROLES), ['system', 'baseline', 'mono']);
  assert.equal(THEMES.length, 21);
  assert.ok(!THEMES.some((t) => /brutalist|telemetry/.test(t.id)), 'the brutalist themes are gone');
  for (const t of THEMES) {
    assert.ok(t.colors.accent && t.colors['bg-surface'] && t.colors['text-main'], t.id);
    assert.ok(t.fonts.system.family && t.fonts.baseline.family && t.fonts.mono.family, t.id);
  }
  // nothing chosen is the default theme
  const none = settingsVars([]);
  assert.equal(none.theme.id, DEFAULT_THEME);
  assert.equal(none.vars['--accent'], themeById(DEFAULT_THEME).colors.accent);
  // picking a theme puts its colors on the note, not its fonts, which follow it; one color changed after is that color only
  const nord = themeById('nord');
  const fields = Object.entries(themeFields(nord)).filter(([, v]) => v).map(([name, text]) => ({ name, text }));
  assert.ok(fields.some((f) => f.name === 'color.accent') && !fields.some((f) => f.name.startsWith('font.')));
  assert.equal(settingsVars(fields).vars['--font-mono'], nord.fonts.mono.family);
  const mine = settingsVars([...fields.filter((f) => f.name !== 'color.accent'), { name: 'color.accent', text: '#ff0000' }, { name: 'font.baseline.size', text: '18' }]);
  assert.equal(mine.vars['--accent'], '#ff0000');
  assert.equal(mine.vars['--bg-surface'], nord.colors['bg-surface']);
  assert.equal(mine.vars['--font-baseline-size'], '18px');
  assert.equal(mine.theme.scheme, 'dark');
  // an older vault named a theme note
  assert.equal(themeIdOf(new Map([['ui.theme', '@:/ui/styles/dracula']])), 'dracula');
  assert.equal(themeIdOf(new Map([['ui.theme', '@:/ui/styles/brutalist-swiss']])), DEFAULT_THEME);
  assert.equal(firstFontName('"SF Mono", "JetBrains Mono", Menlo'), 'SF Mono');
  assert.equal(firstFontName(' Charter, serif'), 'Charter');
  assert.equal(firstFontName('system-ui, sans-serif'), 'System UI');
});

test('appendQuoteContent appends a new quote after <hr />', async () => {
  const { appendQuoteContent, quoteOf } = await import('../annotate.js');
  assert.equal(
    appendQuoteContent('> First quote\n\nMy note\n', 'Second quote'),
    `> First quote\n\nMy note\n\n<hr />\n\n${quoteOf('Second quote')}`,
  );
  assert.equal(appendQuoteContent('', 'Only quote'), quoteOf('Only quote'));
});

test('callsIn finds the closed @(...) calls, and not one in code or escaped', async () => {
  const { callsIn } = await import('../lang/thumbnails.js');
  const { languageFor } = await import('../lang/language.js');
  const { EditorState } = await import('@codemirror/state');
  const { ensureSyntaxTree } = await import('@codemirror/language');
  const calls = (doc) => {
    const state = EditorState.create({ doc, extensions: [languageFor('text/vnd.coqui')] });
    ensureSyntaxTree(state, doc.length, 1000);
    return callsIn(state);
  };
  assert.deepEqual(calls('Compare @(note "Vegeta") with **@(note-field "Goku" \'power)**'), [
    { from: 8, to: 24, expr: '(note "Vegeta")' },
    { from: 32, to: 59, expr: '(note-field "Goku" \'power)' },
  ]);
  assert.deepEqual(calls('`@(f)` and \\@(g) and @(open'), []);
});

test('calendar state tracks ephemeral pagination per note id without mutating source', async () => {
  const { getCalendarState, setCalendarState, clearCalendarState } = await import('../calendar.js');
  clearCalendarState();
  assert.equal(getCalendarState('cal-1'), null);
  setCalendarState('cal-1', { mode: 'week', date: '2027-01-17' });
  assert.deepEqual(getCalendarState('cal-1'), { mode: 'week', date: '2027-01-17' });
  setCalendarState('cal-1', null);
  assert.equal(getCalendarState('cal-1'), null);
});

test('what the modeline says an MCP client did to a note', () => {
  assert.equal(mcpNotice({ action: 'created', title: 'Groceries' }), 'MCP created “Groceries”');
  assert.equal(mcpNotice({ action: 'appended', title: ' Groceries ' }), 'MCP added to “Groceries”');
  assert.equal(mcpNotice({ action: 'deleted', title: '' }), 'MCP deleted a note');
});
