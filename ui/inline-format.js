// Inline formatting for the toolbar: wrap the selection in the marker pair,
// or take the markers off when they are already there. Pure text in, a
// change out, so it can be tested without an editor.

export const INLINE_FORMATS = [
  { id: 'bold', label: 'B', title: 'Bold', open: '**', close: '**', key: 'Mod-b' },
  { id: 'italic', label: 'I', title: 'Italic', open: '_', close: '_', key: 'Mod-i' },
  { id: 'strike', label: 'S', title: 'Strikethrough', open: '~', close: '~', key: null },
  { id: 'underline', label: 'U', title: 'Underline', open: '__', close: '__', key: 'Mod-u' },
  { id: 'code', label: '</>', title: 'Monospace', open: '`', close: '`', key: null },
];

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
