// Every vault page has its own module graph and a fixed vault identity. Child pages share the native window's IPC
// transport; callback registration still belongs to the parent transport, so native replies reach their caller.
import { Channel, invoke as nativeInvoke } from '@tauri-apps/api/core';
import * as nativeEvents from '@tauri-apps/api/event';

if (typeof window !== 'undefined' && window.parent !== window && window.parent.location.origin === window.location.origin) {
  window.__TAURI_INTERNALS__ = window.parent.__TAURI_INTERNALS__;
  // what takes a listener away again is the window's too: a second pane that is closed must stop listening
  if (window.parent.__TAURI_EVENT_PLUGIN_INTERNALS__) window.__TAURI_EVENT_PLUGIN_INTERNALS__ = window.parent.__TAURI_EVENT_PLUGIN_INTERNALS__;
}

let vaultId = typeof location === 'undefined' ? null : new URLSearchParams(location.search).get('vault');
export const currentVault = () => vaultId;
export const setVault = (id) => { vaultId = id; };

export function invoke(command, args = {}) {
  return nativeInvoke(command, vaultId ? { vaultId, ...args } : args).then((result) => {
    if (['new_scratch', 'unlock_vault', 'save_scratch', 'lock', 'delete_vault'].includes(command)) {
      window.parent.postMessage({ type: 'coqui:vault-changed', vaultId }, location.origin);
    }
    return result;
  });
}

/** What a command is given to send things back by while it runs: each goes to `handler`, in order. */
export function channel(handler) {
  const c = new Channel();
  c.onmessage = handler;
  return c;
}

/** Whether this page is out of sight: its frame, or the one that is in (a second pane is in a frame of its vault's page). */
export function inHiddenFrame() {
  for (let w = window; w.frameElement; w = w.parent) if (w.frameElement.hidden) return true;
  return false;
}

const MENU = new Set(['new-note', 'new-chat', 'new-repl', 'save', 'save-note', 'save-note-as', 'clone', 'delete-note', 'delete-vault', 'paste-image', 'edit-note', 'side-by-side', 'copy-note', 'remove-thought-blocks', 'export-html', 'import-file', 'import-folder', 'lock-note', 'note-password', 'remove-lock', 'find', 'find-replace', 'find-next', 'find-previous', 'find-selection', 'extract-transclude', 'extract-link']);
export function listen(name, handler) {
  return nativeEvents.listen(name, (event) => {
    if (MENU.has(name) && inHiddenFrame()) return;
    if (event.payload?.vaultId && vaultId && event.payload.vaultId !== vaultId) return;
    handler(event);
  });
}

/** The address of an image in a note or in a keyring (`/note/<id>`, `/sealed/<id>`) with the vault it is in, so the answer
 * comes from that vault and not from whichever is current. Anything else is as it was. */
export function scopedMedia(source, vault) {
  if (!vault || !source || !/^(media:|https?:\/\/media\.)/.test(source) || !/\/(note|sealed)\//.test(source)) return source;
  const url = new URL(source);
  url.searchParams.set('vaultId', vault);
  return url.href;
}

/** Scope media URLs before they load, including HTML returned by thumbnails and components. */
export function scopeMedia(root) {
  if (!vaultId) return;
  for (const element of root.querySelectorAll('[src]')) {
    const source = element.getAttribute('src');
    const scoped = scopedMedia(source, vaultId);
    if (scoped !== source) element.setAttribute('src', scoped);
  }
}

if (typeof MutationObserver !== 'undefined' && typeof document !== 'undefined') new MutationObserver(() => scopeMedia(document)).observe(document.documentElement, { subtree: true, childList: true, attributes: true, attributeFilter: ['src'] });
