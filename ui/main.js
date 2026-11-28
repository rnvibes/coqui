import '@phosphor-icons/web/regular';
import { invoke } from '@tauri-apps/api/core';
import { showLogin } from './login.js';
import { showNote } from './note.js';
import { setContentTypes } from './content-types.js';
import { showFullScreenError } from './full-screen-error.js';
import { setUpTitleBar } from './titlebar.js';

const root = document.getElementById('app');
setUpTitleBar();

/** With no vaults on the list there is no login page: straight into a scratch vault. */
async function start(notice = '') {
  try {
    setContentTypes(await invoke('content_types'));
    const vaults = await invoke('list_vaults');
    if (vaults.length === 0) {
      showNote(root, await invoke('new_scratch'), start, notice);
    } else {
      showLogin(root, (status) => showNote(root, status, start, status.warning ?? ''), null, notice);
    }
  } catch (e) {
    showFullScreenError(root, e);
  }
}

start();
