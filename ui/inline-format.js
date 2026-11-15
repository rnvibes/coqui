// Inline formatting for the toolbar: wrap the selection in the marker pair,
// or take the markers off when they are already there. Pure text in, a
// change out, so it can be tested without an editor.

// Every inline format the markup has, once. The first five are marks; `**` is `<strong>`, `_` is
// `<em>` and `~` is `<del>`, so those tags are not repeated. The rest are tags with no mark.
// `icon` is a Phosphor icon, and `title` is what the button says when you point at it.
export const INLINE_FORMATS = [
  { id: 'bold', icon: 'ph-text-b', title: 'Bold', open: '**', close: '**', key: 'Mod-b' },
  { id: 'italic', icon: 'ph-text-italic', title: 'Italic', open: '_', close: '_', key: 'Mod-i' },
  { id: 'underline', icon: 'ph-text-underline', title: 'Underline', open: '__', close: '__', key: 'Mod-u' },
  { id: 'strike', icon: 'ph-text-strikethrough', title: 'Strikethrough', open: '~', close: '~', key: null },
  { id: 'code', icon: 'ph-code', title: 'Monospace', open: '`', close: '`', key: null },
  { id: 'small', icon: 'ph-text-aa', title: 'Small', open: '<small>', close: '</small>', key: null },
  { id: 'mark', icon: 'ph-highlighter', title: 'Highlight', open: '<mark>', close: '</mark>', key: null },
  { id: 'sub', icon: 'ph-text-subscript', title: 'Subscript', open: '<sub>', close: '</sub>', key: null },
  { id: 'sup', icon: 'ph-text-superscript', title: 'Superscript', open: '<sup>', close: '</sup>', key: null },
  { id: 'ins', icon: 'ph-plus', title: 'Inserted', open: '<ins>', close: '</ins>', key: null },
];

// The built-in inline widgets: they wrap and unwrap like the tag formats above.
export const INLINE_WIDGETS = [
  { id: 'badge', icon: 'ph-seal', title: 'Badge', open: '<badge>', close: '</badge>', key: null },
  { id: 'pill', icon: 'ph-pill', title: 'Pill', open: '<pill>', close: '</pill>', key: null },
  { id: 'kbd', icon: 'ph-keyboard', title: 'Key', open: '<kbd>', close: '</kbd>', key: null },
  { id: 'spoiler', icon: 'ph-eye-slash', title: 'Spoiler', open: '<spoiler>', close: '</spoiler>', key: null },
];

// The built-in block widgets. `kind` says what a button does with the selection:
// `wrap` puts the selected lines inside the tag, on lines of their own; `insert` writes
// `text` at the cursor (a widget with no body), on a line of its own when `block`.
// In `text`, `|` is where the selection (or the cursor) goes.
export const BLOCK_WIDGETS = [
  { id: 'callout', icon: 'ph-info', title: 'Callout', kind: 'wrap', open: '<callout type="info" title="">', close: '</callout>' },
  { id: 'well', icon: 'ph-square', title: 'Well', kind: 'wrap', open: '<well>', close: '</well>' },
  { id: 'card', icon: 'ph-cards', title: 'Card', kind: 'wrap', open: '<card title="">', close: '</card>' },
  { id: 'banner', icon: 'ph-flag-banner', title: 'Banner', kind: 'wrap', open: '<banner title="">', close: '</banner>' },
  { id: 'quote', icon: 'ph-quotes', title: 'Quote', kind: 'wrap', open: '<quote by="">', close: '</quote>' },
  { id: 'toggle', icon: 'ph-caret-circle-down', title: 'Toggle', kind: 'wrap', open: '<toggle title="">', close: '</toggle>' },
  { id: 'columns', icon: 'ph-columns', title: 'Columns', kind: 'insert', block: true, text: '<columns>\n<col>\n|\n</col>\n<col>\n\n</col>\n</columns>' },
  { id: 'tabs', icon: 'ph-tabs', title: 'Tabs', kind: 'insert', block: true, text: '<tabs>\n<tab label="One">\n|\n</tab>\n<tab label="Two">\n\n</tab>\n</tabs>' },
  { id: 'progress', icon: 'ph-chart-bar-horizontal', title: 'Progress', kind: 'insert', block: false, text: '<progress value="|" max="100"/>' },
  { id: 'stat', icon: 'ph-gauge', title: 'Stat', kind: 'insert', block: true, text: '<stat label="|" value="" unit=""/>' },
  { id: 'toc', icon: 'ph-list-numbers', title: 'Table of contents', kind: 'insert', block: true, text: '<toc/>|' },
  { id: 'backlinks', icon: 'ph-link-simple', title: 'Backlinks', kind: 'insert', block: true, text: '<backlinks/>|' },
  { id: 'citation', icon: 'ph-book-bookmark', title: 'Cite', kind: 'insert', block: false, text: '<citation note="|" format="apa7"/>' },
];

/** What a block widget button says when pointed at. */
export function widgetTitle(w) {
  const shown = w.kind === 'wrap' ? `${w.open}…${w.close}` : w.text.replace('|', '');
  return `${w.title} (${shown.split('\n')[0]}${w.kind === 'insert' && w.text.includes('\n') ? '…' : ''})`;
}

/**
 * The change a block widget makes on the selection [from, to], in the same shape as
 * `toggleInline`. A wrap takes whole lines: the tag opens on a line before the first
 * selected line and closes on a line after the last.
 */
export function applyWidget(text, from, to, w) {
  const lineStart = (p) => text.lastIndexOf('\n', p - 1) + 1;
  const lineEnd = (p) => {
    const e = text.indexOf('\n', p);
    return e === -1 ? text.length : e;
  };
  if (w.kind === 'wrap') {
    const a = lineStart(from);
    // a selection ending at the very start of a line does not take that line
    const b = to > from && to === lineStart(to) ? to - 1 : lineEnd(to);
    const body = text.slice(a, b);
    const insert = `${w.open}\n${body}\n${w.close}`;
    const inner = a + w.open.length + 1;
    return { changes: [{ from: a, to: b, insert }], selection: { anchor: inner, head: inner + body.length } };
  }
  const at = w.block ? lineStart(from) === from && lineEnd(to) === to : true;
  const sel = text.slice(from, to);
  const [before, after] = w.text.split('|');
  // a block widget needs a line of its own: break the line around it when there is text beside it
  const lead = w.block && !at && lineStart(from) !== from ? '\n' : '';
  const tail = w.block && !at && lineEnd(to) !== to ? '\n' : '';
  const insert = `${lead}${before}${sel}${after}${tail}`;
  const anchor = from + lead.length + before.length;
  return { changes: [{ from, to, insert }], selection: { anchor, head: anchor + sel.length } };
}

/** What a button says when pointed at: its name, what it writes, and its key. */
export function formatTitle(fmt) {
  const parts = fmt.key ? fmt.key.replace('Mod', 'Cmd').split('-') : [];
  const key = parts.length ? `, ${parts.map((p, i) => (i === parts.length - 1 ? p.toUpperCase() : p)).join('+')}` : '';
  return `${fmt.title} (${fmt.open}…${fmt.close}${key})`;
}

/** The marker lengths around [from, to), or null when the format is not applied there. */
function wrapped(text, from, to, fmt) {
  const { open, close } = fmt;
  // a single `_` is not italic when it is half of a `__` underline
  const longer = (i, step) => open.length === 1 && text[i + step] === open;
  if (
    text.slice(Math.max(0, from - open.length), from) === open &&
    text.slice(to, to + close.length) === close &&
    !longer(from - 1, -1) &&
    !longer(to + close.length - 1, 1)
  ) {
    return { inside: false };
  }
  const sel = text.slice(from, to);
  if (sel.length >= open.length + close.length && sel.startsWith(open) && sel.endsWith(close)) {
    return { inside: true };
  }
  return null;
}

export function isActive(text, from, to, fmt) {
  return wrapped(text, from, to, fmt) !== null;
}

/**
 * The change that toggles `fmt` on the selection [from, to]:
 * `{ changes: [{from, to, insert}], selection: { anchor, head } }`. Positions
 * all refer to the text before the change.
 */
export function toggleInline(text, from, to, fmt) {
  const w = wrapped(text, from, to, fmt);
  const o = fmt.open.length;
  const c = fmt.close.length;
  if (w && !w.inside) {
    return {
      changes: [
        { from: from - o, to: from, insert: '' },
        { from: to, to: to + c, insert: '' },
      ],
      selection: { anchor: from - o, head: to - o },
    };
  }
  if (w && w.inside) {
    return {
      changes: [
        { from, to: from + o, insert: '' },
        { from: to - c, to, insert: '' },
      ],
      selection: { anchor: from, head: to - o - c },
    };
  }
  return {
    changes: [
      { from, to: from, insert: fmt.open },
      { from: to, to, insert: fmt.close },
    ],
    selection: { anchor: from + o, head: to + o },
  };
}
