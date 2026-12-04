// What a page remembers of how it was left, kept by the app in one table (src-tauri/src/ui_state.rs): a panel's tab, how it
// was sorted, what was folded. A value is anything JSON can hold. It is read from the app once, when the page is drawn,
// and held here: reading is then immediate, and a change is written to the app as it is made.

/** The place a page's state is kept under: a vault is named by its file, so that it is found again the next time the app
 *  starts; a tab with no file (a scratch vault) is named by the tab, and is forgotten with the app. */
export const scopeOf = (status, vaultId) => (status?.path ? `vault:${status.path}` : `tab:${vaultId ?? ''}`);

/** `call(command, args)` asks the app. */
export function createUiState(call) {
  const scopes = new Map(); // scope -> Map(key -> value)
  const cacheOf = (scope) => {
    if (!scopes.has(scope)) scopes.set(scope, new Map());
    return scopes.get(scope);
  };

  return {
    /** Read all of `scope` from the app, so that what `open` gives has it. What the page already set stays as it is. */
    async load(scope) {
      const cache = cacheOf(scope);
      try {
        for (const [key, text] of await call('ui_state_list', { scope })) {
          if (cache.has(key)) continue;
          try {
            cache.set(key, JSON.parse(text));
          } catch {
            // a value that is not JSON is not one of ours: left out
          }
        }
      } catch {
        // the page starts as new: nothing is lost that was not only remembered
      }
    },

    /** The state of `scope`: `get(key, fallback)`, `set(key, value)` and `remove(key)`. */
    open(scope) {
      const cache = cacheOf(scope);
      const tell = (command, args) => call(command, { scope, ...args }).catch(() => {});
      return {
        get: (key, fallback) => (cache.has(key) ? cache.get(key) : fallback),
        set(key, value) {
          cache.set(key, value);
          void tell('ui_state_set', { key, value: JSON.stringify(value) });
        },
        remove(key) {
          cache.delete(key);
          void tell('ui_state_delete', { key });
        },
      };
    },
  };
}
