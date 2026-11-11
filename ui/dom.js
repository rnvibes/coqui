/** A plain element: `el('button', 'Save', { type: 'button' })`. No classes, no styling. */
export function el(tag, text, props = {}) {
  const node = document.createElement(tag);
  if (text) node.textContent = text;
  Object.assign(node, props);
  return node;
}

/** A Phosphor icon, by name: `icon('note-pencil')` is `<i class="ph ph-note-pencil">`. */
export function icon(name) {
  return el('i', '', { className: `ph ph-${name}` });
}
