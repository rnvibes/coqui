import { el } from './dom.js';

/** There is no vault, so there is nothing to show: say so across the whole window, with the error. */
export function showFullScreenError(root, error) {
  const box = el('div', '', { className: 'full-screen-error' });
  box.append(el('h1', 'No vault'), el('p', String(error)));
  root.replaceChildren(box);
}
