import '@phosphor-icons/web/regular';
import { invoke } from '@tauri-apps/api/core';
import { showLogin } from './login.js';
import { showNote } from './note.js';
import { setContentTypes } from './content-types.js';
import { el } from './dom.js';

const root = document.getElementById('app');

/** Starting failed, so there is no vault: say so across the whole window, with the error. */
function showFullScreenError(error) {
  root.replaceChildren(el('div', '', { className: 'full-screen-error' }));
  const box = root.firstChild;
  box.append(el('h1', 'No vault'), el('p', String(error)));
}

/** With no vaults on the list there is no login page: straight into a scratch vault. */
async function start(notice = '') {
  try {
    setContentTypes(await invoke('content_types'));
    const vaults = await invoke('list_vaults');
    if (vaults.length === 0) {
      showNote(root, await invoke('new_scratch'), start, notice);
    } else {
      showLogin(root, (status) => showNote(root, status, start), null, notice);
    }
  } catch (e) {
    showFullScreenError(e);
  }
}

start();
