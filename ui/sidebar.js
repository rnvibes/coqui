// The sidebar: the rail of panels, and the panel it opens. The rail and the Notes panel are the app's own (see
// notes-panel.js), and so is Settings (settings-panel.js); every other panel is drawn from components (see src-tauri/src/component and design/UI.design.md) as a
// page, `draw_component(location)`, such as `sidebar.files`. What the user can do in a drawn page is said by `data-*`
// attributes, and acted on here: `data-panel` opens a panel, `data-fold` folds the sidebar, `a[data-id]` opens a note.
// What the user changes in a place (a list folded, the panel open) is that place's own, kept by its location.

import { fileExplorer } from './aside.js';
import { openCreateEventModal } from './calendar.js';
import { handleChromiumClick, mountChromiumSelect } from './chromium.js';
import { libraryAdd } from './library-add.js';
import { markCurrent } from './mark-current.js';
import { createNotesPanel } from './notes-panel.js';
import { createSettingsPanel } from './settings-panel.js';
import { askConfirm } from './dialogs.js';
import { el, icon } from './dom.js';
import { DEFAULT_TITLE_DELIMITER, keptDelimiter } from './title-tree.js';

const STATE_KEY = 'coqui.sidebar';
const FIRST_PANEL = 'sidebar.notes';
const NOTES = FIRST_PANEL;

/** The panels on the rail, in order: where each is, and what it is called and shown as. */
export const PANELS = [
  { location: NOTES, label: 'Notes', icon: 'notebook' },
  { location: 'sidebar.chats', label: 'Chats', icon: 'chat-dots' },
  { location: 'sidebar.library', label: 'Library', icon: 'books' },
  { location: 'sidebar.files', label: 'Files', icon: 'folder' },
  { location: 'sidebar.calendar', label: 'Calendar', icon: 'calendar' },
  { location: 'sidebar.repl', label: 'REPL', icon: 'terminal' },
  { location: 'sidebar.chromium', label: 'Browser', icon: 'globe' },
  // at the foot of the rail, above the fold control
  { location: 'sidebar.settings', label: 'Settings', icon: 'gear-six', foot: true },
];
const SETTINGS = 'sidebar.settings';
const CALENDAR = 'sidebar.calendar';

/** The sidebar as an older version kept it, in the page's own storage: read once, when the app has nothing of it yet. */
function legacyState() {
  try {
    return JSON.parse(localStorage.getItem(STATE_KEY) || '{}');
  } catch {
    return {};
  }
}

/** What the sidebar was left as: the panel open, whether it is folded, and the lists folded, by location. `ui` is the
 *  page's kept state (ui-state.js). */
export function loadSidebarState(ui) {
  const fresh = {
    panel: FIRST_PANEL,
    folded: false,
    closed: [],
    opened: [],
    tab: '',
    notesTab: 'notes',
    notesSort: 'modified',
    notesDesc: true,
    notesSystem: false,
    notesIndexTag: '',
    notesDelimiter: DEFAULT_TITLE_DELIMITER,
    notesFlat: false,
    notesSearchIn: 'title',
    notesReplaceMode: 'glob',
  };
  try {
    const kept = ui.get(STATE_KEY) ?? legacyState();
    const sort = ['modified', 'title', 'created'].includes(kept.notesSort) ? kept.notesSort : fresh.notesSort;
    return {
      // the calendar takes the main page with it, so a start is never with it open
      panel: PANELS.some((p) => p.location === kept.panel) && kept.panel !== CALENDAR ? kept.panel : fresh.panel,
      tab: typeof kept.tab === 'string' ? kept.tab : '',
      folded: kept.folded === true,
      closed: Array.isArray(kept.closed) ? kept.closed.filter((l) => typeof l === 'string') : [],
      opened: Array.isArray(kept.opened) ? kept.opened.filter((l) => typeof l === 'string') : [],
      notesTab: ['notes', 'search', 'index'].includes(kept.notesTab) ? kept.notesTab : fresh.notesTab,
      notesSort: sort,
      notesDesc: typeof kept.notesDesc === 'boolean' ? kept.notesDesc : sort !== 'title',
      notesSystem: kept.notesSystem === true,
      notesIndexTag: typeof kept.notesIndexTag === 'string' ? kept.notesIndexTag : '',
      notesDelimiter: keptDelimiter(kept),
      notesFlat: kept.notesFlat === true,
      notesSearchIn: kept.notesSearchIn === 'content' ? 'content' : 'title',
      notesReplaceMode: ['glob', 'regex', 'plain'].includes(kept.notesReplaceMode) ? kept.notesReplaceMode : 'glob',
    };
  } catch {
    return fresh;
  }
}

export function saveSidebarState(state, ui) {
  ui.set(STATE_KEY, state);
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

/**
 * The sidebar in `aside`: the rail in `rail`, the open panel in `panel`. `call` asks the app, `decorate` wires a page
 * as the note view does, `onOpen(id)` opens a note, `onLink(e)` follows any other link, `onFile(entry)` opens a file,
 * `onFilesShown()` is told when the Files panel is opened, `onFilesLeft()` when another panel is.
 */
export function createSidebar({ ui, aside, rail, panel, call, decorate, getCurrentId, onOpen, onLink, onFile, onFilesShown, onFilesLeft, showMain, closeMain, onCreateNote, onNewNote, onImportNote, getDialog, onNewRepl, onNewChat, onAddModel, setMessage, onTitleSpacing }) {
  const state = loadSidebarState(ui);
  const persist = () => saveSidebarState(state, ui);
  // The calendar looks at one date, `focus` (`2026-03-15`, or null for today), in the main page as `view` (month, week or
  // day). The panel lists around it and the main page shows it; a row or a button says what it becomes.
  const calendar = { focus: null, view: 'month' };
  let files = null;
  let library = null;
  let ticket = 0;
  const confirmDialog = (heading, text, label) => {
    const dialogEl = getDialog?.();
    return dialogEl ? askConfirm(dialogEl, heading, text, label) : Promise.resolve(false);
  };
  const notes = createNotesPanel({
    call,
    state,
    save: persist,
    getCurrentId,
    setMessage,
    showMain: (node, opts) => showMain?.(node, opts),
    onOpen,
    confirm: confirmDialog,
    closeMain,
    onCreate: onCreateNote,
    onNewNote,
    onImportNote,
    onDelimiter: (delimiter) => onTitleSpacing?.(delimiter),
  });
  const settings = createSettingsPanel({
    call,
    setMessage,
    confirm: confirmDialog,
    onAddModel,
    showMain: (node, opts) => showMain(node, opts),
    onTitleSpacing: () => onTitleSpacing?.(state.notesDelimiter),
  });

  // the rail: an icon for each panel, and the control that folds the sidebar
  const railNav = el('nav', '', { className: 'rail' });
  const railPanels = el('div', '', { className: 'rail-panels' });
  const railFoot = el('div', '', { className: 'rail-foot' });
  for (const p of PANELS) {
    const a = el('a', '', { href: '#', className: 'rail-panel', title: p.label });
    a.setAttribute('role', 'button');
    a.setAttribute('aria-label', p.label);
    a.dataset.panel = p.location;
    a.append(icon(p.icon));
    (p.foot ? railFoot : railPanels).append(a);
  }
  const foldControl = el('a', '', { href: '#', className: 'rail-fold', title: 'Fold the sidebar' });
  foldControl.setAttribute('role', 'button');
  foldControl.setAttribute('aria-label', 'Fold the sidebar');
  foldControl.dataset.fold = '';
  foldControl.append(icon('sidebar-simple'));
  railFoot.append(foldControl);
  railNav.append(railPanels, railFoot);
  rail.replaceChildren(railNav);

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
        persist();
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

  /** Draw the open panel again, as the vault is now. */
  async function refresh() {
    const mine = ++ticket;
    paintRail();
    if (state.panel === NOTES) {
      if (panel.firstChild !== notes.root || panel.childNodes.length !== 1) panel.replaceChildren(notes.root);
      return notes.refresh();
    }
    if (state.panel === SETTINGS) {
      if (panel.firstChild !== settings.root || panel.childNodes.length !== 1) panel.replaceChildren(settings.root);
      return settings.refresh();
    }
    let html;
    try {
      html = await call('draw_component', { location: state.panel, focus: calendar.focus });
    } catch (e) {
      setMessage(String(e));
      html = '';
    }
    if (mine !== ticket) return; // a newer refresh has started; this answer is old
    paintPanel(html);
  }

  async function openPanel(location) {
    // the open panel's icon folds the sidebar, as the fold control does
    if (location === state.panel && !state.folded) return fold();
    state.panel = location;
    state.folded = false;
    persist();
    paintRail();
    await refresh();
    if (location === CALENDAR) {
      await drawMain();
      return;
    }
    // Settings' menu is in the sidebar, and the page picked in it is where the note was
    if (location === SETTINGS) {
      await settings.show();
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
    persist();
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
      persist();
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
  const onWindowFocus = () => {
    if (!state.folded && panel.querySelector('[data-mount="files"]')) void files?.refresh();
  };
  window.addEventListener('focus', onWindowFocus);

  paintRail();
  return {
    refresh,
    /** Let go of what the sidebar holds outside its own elements: the page is drawn again, with a sidebar of its own. */
    dispose: () => window.removeEventListener('focus', onWindowFocus),
    /** Refresh only if `location` is currently open and unfolded. */
    refreshIf: (location) => {
      if (!state.folded && state.panel === location) void refresh();
    },
    /** Mark the note being read in the open panel, without drawing it again. */
    markCurrent: () => (state.panel === NOTES ? notes.markCurrent() : markCurrent(panel, getCurrentId())),
    /** Open Settings at `page` (a page of its menu), its page in the main area. */
    settings: async (page) => {
      state.panel = SETTINGS;
      state.folded = false;
      persist();
      paintRail();
      await refresh();
      await settings.show(page);
    },
    /** Open the Notes panel on the Index, at `tag`. */
    showTag: async (tag) => {
      if (state.panel !== NOTES || state.folded) {
        state.panel = NOTES;
        state.folded = false;
        persist();
        await refresh();
      }
      await notes.showTag(tag);
    },
    /** Open the Notes panel with the search box ready. */
    search: async () => {
      if (state.panel !== NOTES || state.folded) {
        state.panel = NOTES;
        state.folded = false;
        persist();
        await refresh();
      }
      notes.focusSearch();
    },
  };
}
