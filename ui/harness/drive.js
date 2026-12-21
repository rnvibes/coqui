// Helpers for driving the real page: find things, press keys, fire menu events, wait.

export const M = () => window.__mock;
export const wait = (ms = 60) => new Promise((resolve) => setTimeout(resolve, ms));
export const $ = (selector, root = document) => root.querySelector(selector);
export const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

export const key = (target, k, init = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...init }));

/** Fire a menu event and wait for every listener to be called. */
export const emit = (name) => Promise.all((window.__listeners[name] || []).map((f) => f({})));

/** Open the sidebar panel at `sidebar.<name>`, from its icon on the rail (an open panel's icon would fold it). */
export const panel = (name) => {
  const icon = $(`[data-panel="sidebar.${name}"]`);
  if (icon && icon.getAttribute('aria-pressed') !== 'true') icon.click();
};
export const button = (label) => $$('button').find((b) => b.textContent === label || b.getAttribute('aria-label') === label);
export const click = async (element, ms = 100) => {
  element.click();
  await wait(ms);
};

export const seed = (id, title, content) => M().notes.set(id, { id, title, content, content_type: 'text/vnd.coqui', tags: [], fields: [] });

export const byTitleIn = (t) => [...M().notes.values()].find((n) => n.title === t);

export const view = () => $('#note-view').textContent;
export const title = () => $('input[name=title]').value;
export const message = () => $('p[role=alert]').textContent;
export const editing = () => !$('#note-edit').hidden;

export const setTitle = (text) => {
  const input = $('input[name=title]');
  input.value = text;
  input.dispatchEvent(new Event('input', { bubbles: true }));
};

/** The CodeMirror view behind the editor, found from the page. */
export const editor = () => $('#note-edit .cm-content').cmTile.view;
export const setDoc = (text) => editor().dispatch({ changes: { from: 0, to: editor().state.doc.length, insert: text } });

/** Esc Esc in the editor: save and back to the view. */
export const escEsc = async () => {
  const target = $('.cm-content');
  key(target, 'Escape');
  key(target, 'Escape');
  await wait(150);
};

/** `:` in view mode, the command, Enter. */
export const command = async (text) => {
  key(document.body, ':');
  await wait(30);
  const input = $$('#app > form input')[0];
  input.value = text;
  input.form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
};
