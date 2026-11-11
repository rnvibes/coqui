import '@phosphor-icons/web/regular';
import { invoke } from '@tauri-apps/api/core';
import { showLogin } from './login.js';
import { showNote } from './note.js';

const root = document.getElementById('app');

/** With no vaults on the list there is no login page: straight into a scratch vault. */
async function start(notice = '') {
  const vaults = await invoke('list_vaults');
  if (vaults.length === 0) {
    showNote(root, await invoke('new_scratch'), start, notice);
  } else {
    showLogin(root, (status) => showNote(root, status, start), null, notice);
  }
}

start();
