// Edit ▸ Find in the note's editor: CodeMirror's own search panel (which also replaces), opened from the menu as its
// keys open it. A word to look for can be taken from the selection, as a Mac's Use Selection for Find does.

import { findNext, findPrevious, getSearchQuery, openSearchPanel, SearchQuery, setSearchQuery } from '@codemirror/search';

/** The text selected in `view`, if it is on one line: what Use Selection for Find looks for. */
export function selectedText(view) {
  const { from, to } = view.state.selection.main;
  const text = view.state.sliceDoc(from, to);
  return text && !text.includes('\n') ? text : '';
}

/**
 * Open the search panel in `view`, its field focused: the replace field when `replace`, and set to `search` when one is
 * given (the other settings of the search are kept).
 */
export function openFind(view, { replace = false, search = '' } = {}) {
  if (search) {
    const was = getSearchQuery(view.state);
    view.dispatch({ effects: setSearchQuery.of(new SearchQuery({ search, caseSensitive: was.caseSensitive, regexp: was.regexp, wholeWord: was.wholeWord, replace: was.replace })) });
  }
  openSearchPanel(view);
  const field = view.dom.querySelector(replace ? '.cm-search input[name=replace]' : '.cm-search input[name=search]');
  field?.focus();
  field?.select();
}

/** The next match (or the one before, `backwards`); with nothing to look for yet, the panel is opened to ask. */
export function findAgain(view, backwards = false) {
  if (!getSearchQuery(view.state).valid) return openFind(view);
  (backwards ? findPrevious : findNext)(view);
}
