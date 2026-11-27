// The sidebar, drawn from components (see src-tauri/src/component and docs/UI.design.md). The app draws each place as a
// page, `draw_component(location)`: the rail at `sidebar.collapsed`, and the panel it opens, such as `sidebar.notes`.
// What the user can do is said in the page by `data-*` attributes, and acted on here: `data-panel` opens a panel,
// `data-fold` folds the sidebar, `a[data-id]` opens a note. What the user changes in a place (a list folded, the panel
// open) is that place's own, kept by its location.

import { fileExplorer } from './aside.js';
import { openCreateEventModal } from './calendar.js';
import { handleChromiumClick, mountChromiumSelect } from './chromium.js';
import { libraryAdd } from './library-add.js';

const STATE_KEY = 'coqui.sidebar';
const RAIL = 'sidebar.collapsed';
const FIRST_PANEL = 'sidebar.notes';
const CALENDAR = 'sidebar.calendar';

/** What the sidebar was left as: the panel open, whether it is folded, and the lists folded, by location. */
export function loadSidebarState() {
  const fresh = { panel: FIRST_PANEL, folded: false, closed: [], opened: [], tab: '' };
  try {
    const kept = JSON.parse(localStorage.getItem(STATE_KEY) || '{}');
    return {
      // the calendar takes the main page with it, so a start is never with it open
      panel: typeof kept.panel === 'string' && kept.panel && kept.panel !== CALENDAR ? kept.panel : fresh.panel,
      tab: typeof kept.tab === 'string' ? kept.tab : '',
      folded: kept.folded === true,
      closed: Array.isArray(kept.closed) ? kept.closed.filter((l) => typeof l === 'string') : [],
      opened: Array.isArray(kept.opened) ? kept.opened.filter((l) => typeof l === 'string') : [],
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

/**
 * The values a drawn page asks its styles to read, in `data-vars="top:870;lane:1"`: each is set as the custom property
 * `--top`, `--lane`. (The page's writer refuses custom properties in a `style`, so they come this way.)
 */
export function applyVars(root) {
  for (const e of root.querySelectorAll('[data-vars]')) {
    for (const pair of e.dataset.vars.split(';')) {
      const at = pair.indexOf(':');
      if (at > 0) e.style.setProperty(`--${pair.slice(0, at)}`, pair.slice(at + 1));
    }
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
export function createSidebar({ aside, rail, panel, call, decorate, getCurrentId, onOpen, onLink, onFile, onFilesShown, onFilesLeft, showMain, getDialog, onNewRepl, onNewChat, setMessage }) {
  const state = loadSidebarState();
  // The calendar looks at one date, `focus` (`2026-03-15`, or null for today), in the main page as `view` (month, week or
  // day). The panel lists around it and the main page shows it; a row or a button says what it becomes.
  const calendar = { focus: null, view: 'month' };
  let files = null;
  let library = null;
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
      const defaultOpen = d.dataset.defaultOpen !== 'false';
      if (defaultOpen && state.closed.includes(d.dataset.location)) d.open = false;
      else if (!defaultOpen && state.opened.includes(d.dataset.location)) d.open = true;
      d.addEventListener('toggle', () => {
        const at = d.dataset.location;
        state.closed = state.closed.filter((l) => l !== at);
        state.opened = state.opened.filter((l) => l !== at);
        if (defaultOpen && !d.open) state.closed.push(at);
        else if (!defaultOpen && d.open) state.opened.push(at);
        saveSidebarState(state);
      });
    }
    const tabs = [...panel.querySelectorAll('[data-cal-tab]')];
    if (tabs.length) showTab(tabs.some((t) => t.dataset.calTab === state.tab) ? state.tab : tabs[0].dataset.calTab);
    const mount = panel.querySelector('[data-mount="files"]');
    if (mount) {
      files ??= fileExplorer(onFile);
      mount.append(files.root);
    }
    const libraryMount = panel.querySelector('[data-mount="library-add"]');
    if (libraryMount) {
      library ??= libraryAdd({ call, onOpen, refresh });
      libraryMount.append(library.root);
    }
    const chromiumSelectMount = panel.querySelector('[data-mount="chromium-select"]');
    if (chromiumSelectMount) {
      mountChromiumSelect(chromiumSelectMount, { call, showMain, setMessage });
    }
    decorate(panel);
    markCurrent(panel, getCurrentId());
  };

  /** The calendar's tab `place` is the one showing. */
  function showTab(place) {
    state.tab = place;
    for (const t of panel.querySelectorAll('[data-cal-tab]')) t.setAttribute('aria-selected', String(t.dataset.calTab === place));
    for (const p of panel.querySelectorAll('[data-cal-tab-panel]')) p.hidden = p.dataset.calTabPanel !== place;
  }

  /**
   * Where a press on an empty place in the main page is: the day of a month's cell, or the day and the hour of a place in a
   * column of hours (`2026-03-16T14:00`); null if it is not a place to make an event on.
   */
  function slotAt(e) {
    const day = e.target.closest('td.cal-day, .cal-track, .cal-allday');
    if (!day?.dataset.date) return null;
    if (!day.classList.contains('cal-track')) return day.dataset.date;
    const box = day.getBoundingClientRect();
    const hour = Math.min(23, Math.max(0, Math.floor(((e.clientY - box.top) / box.height) * 24)));
    return `${day.dataset.date}T${String(hour).padStart(2, '0')}:00`;
  }

  const onMainClick = (e) => {
    const at = e.target.closest && e.target.closest('[data-cal-view], a[data-id]');
    if (at) {
      e.preventDefault();
      if (at.dataset.id) onOpen(at.dataset.id);
      else void look(at.dataset.calView, at.dataset.calFocus);
      return;
    }
    // an empty place is where an event is made
    const slot = slotAt(e);
    const dialogEl = getDialog?.();
    if (slot && dialogEl) {
      e.preventDefault();
      void openCreateEventModal(slot, { call, setMessage, dialogEl, onCreated: () => drawMain() });
    }
  };

  /** Draw the calendar's main page, around the focus. */
  async function drawMain() {
    let html;
    try {
      html = await call('draw_component', { location: `main.calendar.${calendar.view}`, focus: calendar.focus });
    } catch (e) {
      return setMessage(String(e));
    }
    if (state.panel !== CALENDAR) return; // the panel was left while it was drawn
    const page = showMain(html, { kind: 'calendar', title: `${calendar.view} ${calendar.focus ?? 'today'}`, onClick: onMainClick });
    applyVars(page);
    // a day of hours opens at the time it is now, if today is in it, and otherwise at the morning rather than at midnight
    const now = page.querySelector('.cal-now');
    if (now) now.scrollIntoView({ block: 'center' });
    else page.querySelector('.cal-hourlabel[data-hour="7"]')?.scrollIntoView({ block: 'start' });
  }

  /** Look at `focus` as a `view`: the panel is drawn around it, and the main page shows it. */
  async function look(view, focus) {
    calendar.view = view;
    calendar.focus = focus;
    await Promise.all([refresh(), drawMain()]);
  }

  /** Draw the rail and the open panel again, as the vault is now. */
  async function refresh() {
    const mine = ++ticket;
    const draw = (location) =>
      call('draw_component', { location, focus: calendar.focus }).catch((e) => {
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
    if (location === CALENDAR) {
      await drawMain();
      return;
    }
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
    const at = e.target.closest && e.target.closest('[data-panel], [data-fold], a[data-id], [data-cal-view], [data-cal-tab], [data-chromium-action], [data-chromium-tab], [data-chromium-copy], [data-repl-action], [data-chat-action]');
    if (!at) {
      onLink(e);
      return;
    }
    e.preventDefault();
    if (at.dataset.panel) void openPanel(at.dataset.panel);
    else if (at.dataset.calView) void look(at.dataset.calView, at.dataset.calFocus);
    else if (at.dataset.calTab) {
      showTab(at.dataset.calTab);
      saveSidebarState(state);
    }
    else if (at.dataset.chromiumAction || at.dataset.chromiumTab || at.dataset.chromiumCopy) {
      void handleChromiumClick(at, { panel, call, refresh, onOpen, showMain, setMessage });
    }
    else if (at.dataset.replAction === 'new') {
      onNewRepl?.();
    }
    else if (at.dataset.chatAction === 'new') {
      onNewChat?.();
    }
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
    /** Refresh only if `location` is currently open and unfolded. */
    refreshIf: (location) => {
      if (!state.folded && state.panel === location) void refresh();
    },
    /** Mark the note being read in the open panel, without drawing it again. */
    markCurrent: () => markCurrent(panel, getCurrentId()),
  };
}
