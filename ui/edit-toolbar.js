// The editor's toolbar: a button for each inline format and widget, which changes the editor's selection.

import { el } from './dom.js';
import { INLINE_FORMATS, INLINE_WIDGETS, BLOCK_WIDGETS, applyWidget, formatTitle, toggleInline, widgetTitle } from './inline-format.js';

/** Fill `toolbar` with the buttons, for the editor `getView` gives. Gives `applyFormat`, which the editor's keys use too. */
export function buildEditToolbar(toolbar, getView) {
  function applyFormat(fmt) {
    const view = getView();
    if (!view) return;
    const { from, to } = view.state.selection.main;
    const change = toggleInline(view.state.doc.toString(), from, to, fmt);
    view.dispatch({ changes: change.changes, selection: change.selection });
    view.focus();
  }
  function applyBlockWidget(w) {
    const view = getView();
    if (!view) return;
    const { from, to } = view.state.selection.main;
    const change = applyWidget(view.state.doc.toString(), from, to, w);
    view.dispatch({ changes: change.changes, selection: change.selection });
    view.focus();
  }
  /** A toolbar button: an icon, a tooltip, and what it does to the editor's selection, which pressing it keeps. */
  function toolbarButton(item, title, onClick) {
    const b = el('button', '', { type: 'button', title });
    b.setAttribute('aria-label', item.title);
    b.append(el('i', '', { className: `ph ${item.icon}` }));
    b.tabIndex = -1; // the editor is the first stop; the toolbar is for the pointer
    b.addEventListener('mousedown', (e) => e.preventDefault()); // keep the editor's selection
    b.addEventListener('click', () => onClick(item));
    toolbar.append(b);
  }
  for (const fmt of INLINE_FORMATS) toolbarButton(fmt, formatTitle(fmt), applyFormat);
  for (const fmt of INLINE_WIDGETS) toolbarButton(fmt, formatTitle(fmt), applyFormat);
  for (const w of BLOCK_WIDGETS) toolbarButton(w, widgetTitle(w), applyBlockWidget);
  return { applyFormat, toolbarButton };
}
