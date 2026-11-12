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
