/** A plain element: `el('button', 'Save', { type: 'button' })`. No classes, no styling. */
export function el(tag, text, props = {}) {
  const node = document.createElement(tag);
  if (text) node.textContent = text;
  Object.assign(node, props);
  return node;
}
