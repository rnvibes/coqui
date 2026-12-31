// The page's own state, asked of the app (see ui-state.js).
import { invoke } from './bridge.js';
import { createUiState } from './ui-state.js';

export const uiStore = createUiState(invoke);

let open = null;

/**
 * The state of the vault this page shows, for what is small enough to be a string: `pageState.use(scope)` says whose it is
 * (once, as the page is drawn), `get(key, fallback)` and `set(key, value)` are the rest. What an older version kept under
 * the same name in the page's own storage is read until the app has a value.
 */
export const pageState = {
  use: (scope) => (open = uiStore.open(scope)),
  /** The state another page of the same vault has open: a second pane has the first's, so neither writes over the other. */
  share: (state) => (open = state),
  get(key, fallback) {
    const value = open?.get(key);
    if (value !== undefined) return value;
    try {
      return localStorage.getItem(key) ?? fallback;
    } catch {
      return fallback;
    }
  },
  set(key, value) {
    open?.set(key, String(value));
  },
};
