// The sidebar, drawn from components (see src-tauri/src/component and docs/UI.design.md). The app draws each place as a
// page, `draw_component(location)`: the rail at `sidebar.collapsed`, and the panel it opens, such as `sidebar.notes`.
// What the user can do is said in the page by `data-*` attributes, and acted on here: `data-panel` opens a panel,
// `data-fold` folds the sidebar, `a[data-id]` opens a note. What the user changes in a place (a list folded, the panel
// open) is that place's own, kept by its location.

import { fileExplorer } from './aside.js';

const STATE_KEY = 'coqui.sidebar';
const RAIL = 'sidebar.collapsed';
const FIRST_PANEL = 'sidebar.notes';

/** What the sidebar was left as: the panel open, whether it is folded, and the lists folded, by location. */
export function loadSidebarState() {
  const fresh = { panel: FIRST_PANEL, folded: false, closed: [] };
  try {
    const kept = JSON.parse(localStorage.getItem(STATE_KEY) || '{}');
    return {
      panel: typeof kept.panel === 'string' && kept.panel ? kept.panel : fresh.panel,
      folded: kept.folded === true,
      closed: Array.isArray(kept.closed) ? kept.closed.filter((l) => typeof l === 'string') : [],
    };
  } catch {
    return fresh;
  }
}

export function saveSidebarState(state) {
  try {
    localStorage.setItem(STATE_KEY, JSON.stringify(state));
  } catch {
    // the sidebar works the same without it; it only starts as it first was
  }
}

/** Mark the note being read, wherever a list in `root` shows it. */
export function markCurrent(root, id) {
  for (const li of root.querySelectorAll('li.current')) li.classList.remove('current');
  if (!id) return;
  for (const a of root.querySelectorAll('a[data-id]')) {
    if (a.dataset.id === id) a.closest('li')?.classList.add('current');
  }
}

/**
 * The sidebar in `aside`: the rail in `rail`, the open panel in `panel`. `call` asks the app, `decorate` wires a page
 * as the note view does, `onOpen(id)` opens a note, `onLink(e)` follows any other link, `onFile(entry)` opens a file,
 * `onFilesShown()` is told when the Files panel is opened, `onFilesLeft()` when another panel is.
 */
export function createSidebar({ aside, rail, panel, call, decorate, getCurrentId, onOpen, onLink, onFile, onFilesShown, onFilesLeft, setMessage }) {
  const state = loadSidebarState();
  let files = null;
  let ticket = 0;

  const paintRail = () => {
    aside.classList.toggle('folded', state.folded);
    for (const a of rail.querySelectorAll('[data-panel]')) {
      a.setAttribute('aria-pressed', String(!state.folded && a.dataset.panel === state.panel));
    }
  };

  const paintPanel = (html) => {
    panel.innerHTML = html;
    for (const d of panel.querySelectorAll('details[data-location]')) {
      if (state.closed.includes(d.dataset.location)) d.open = false;
      d.addEventListener('toggle', () => {
        const at = d.dataset.location;
        state.closed = state.closed.filter((l) => l !== at);
        if (!d.open) state.closed.push(at);
        saveSidebarState(state);
      });
    }
    const mount = panel.querySelector('[data-mount="files"]');
    if (mount) {
      files ??= fileExplorer(onFile);
      mount.append(files.root);
    }
    decorate(panel);
    markCurrent(panel, getCurrentId());
  };

  /** Draw the rail and the open panel again, as the vault is now. */
  async function refresh() {
    const mine = ++ticket;
    const draw = (location) =>
      call('draw_component', { location }).catch((e) => {
        setMessage(String(e));
        return '';
      });
    const [railHtml, panelHtml] = await Promise.all([draw(RAIL), draw(state.panel)]);
    if (mine !== ticket) return; // a newer refresh has started; this answer is old
    rail.innerHTML = railHtml;
    // a panel that is no longer on the rail is not opened again: the first one there is
    const first = rail.querySelector('[data-panel]');
    if (first && !rail.querySelector(`[data-panel="${CSS.escape(state.panel)}"]`)) {
      state.panel = first.dataset.panel;
      saveSidebarState(state);
      return refresh();
    }
    paintRail();
    paintPanel(panelHtml);
  }

  async function openPanel(location) {
    // the open panel's icon folds the sidebar, as the fold control does
    if (location === state.panel && !state.folded) return fold();
    state.panel = location;
    state.folded = false;
    saveSidebarState(state);
    paintRail();
    await refresh();
    if (panel.querySelector('[data-mount="files"]')) {
      void files?.refresh();
      onFilesShown?.();
    } else {
      onFilesLeft?.();
    }
  }

  function fold() {
    state.folded = !state.folded;
    saveSidebarState(state);
    paintRail();
  }

  aside.addEventListener('click', (e) => {
    const at = e.target.closest && e.target.closest('[data-panel], [data-fold], a[data-id]');
    if (!at) {
      onLink(e);
      return;
    }
    e.preventDefault();
    if (at.dataset.panel) void openPanel(at.dataset.panel);
    else if (at.hasAttribute('data-fold')) fold();
    else onOpen(at.dataset.id);
  });
  aside.addEventListener('auxclick', onLink); // a middle click must not open a window either
  window.addEventListener('focus', () => {
    if (!state.folded && panel.querySelector('[data-mount="files"]')) void files?.refresh();
  });

  paintRail();
  return {
    refresh,
    /** Mark the note being read in the open panel, without drawing it again. */
    markCurrent: () => markCurrent(panel, getCurrentId()),
  };
}
