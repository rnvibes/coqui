import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { showBackups } from './backups.js';
import { el } from './dom.js';

/**
 * The login page: the list of known vaults, a passphrase, Unlock, New and
 * Open file. Plain elements, no styling.
 */
export async function showLogin(root, onOpened, selected = null, notice = '') {
  const vaults = await invoke('list_vaults');
  root.replaceChildren();

  const form = el('form');
  form.append(el('h1', 'Coqui'));
  form.append(el('h2', 'Vaults'));

  const list = el('div');
  const firstUsable = vaults.find((v) => v.exists);
  const chosen = selected ?? firstUsable?.path ?? null;
  for (const v of vaults) {
    const row = el('div');
    const label = el('label');
    const radio = el('input', '', { type: 'radio', name: 'vault', value: v.path, checked: v.path === chosen, disabled: !v.exists });
    label.append(radio, ` ${v.name}${v.exists ? '' : ' (missing)'} `, el('small', v.path));
    const remove = el('button', 'Remove from list', { type: 'button' });
    remove.addEventListener('click', async () => {
      await invoke('forget_vault', { path: v.path });
      showLogin(root, onOpened);
    });
    row.append(label, ' ', remove);
    list.append(row);
  }
  form.append(list);

  const pass = el('input', '', { type: 'password', name: 'passphrase', autocomplete: 'off' });
  const passLabel = el('label', 'Passphrase: ');
  passLabel.append(pass);
  const unlock = el('button', 'Unlock', { type: 'submit' });
  const safeUnlock = el('button', 'Safe mode', { type: 'button', title: 'Unlock without running scripts' });
  form.append(el('p'), passLabel, ' ', unlock, ' ', safeUnlock);

  const error = el('p', notice, { role: 'alert' });
  form.append(error);

  const fresh = el('button', 'New', { type: 'button' });
  fresh.addEventListener('click', async () => onOpened(await invoke('new_scratch')));
  const openFile = el('button', 'Open file…', { type: 'button' });
  openFile.addEventListener('click', async () => {
    const path = await open({ multiple: false, directory: false });
    if (!path) return;
    try {
      await invoke('add_vault', { path });
      showLogin(root, onOpened, path);
    } catch (e) {
      error.textContent = String(e);
    }
  });
  const backups = el('button', 'Backups…', { type: 'button' });
  const dialog = el('dialog');
  backups.addEventListener('click', () => void showBackups(dialog, (path) => showLogin(root, onOpened, path, `Restored as ${path}`)));
  form.append(fresh, ' ', openFile, ' ', backups);

  const doUnlock = async (safeMode) => {
    const picked = form.querySelector('input[name=vault]:checked');
    if (!picked) {
      error.textContent = 'Pick a vault.';
      return;
    }
    try {
      onOpened(await invoke('unlock_vault', { path: picked.value, passphrase: pass.value, safeMode }));
    } catch (e) {
      pass.value = '';
      error.textContent = String(e);
    }
  };

  safeUnlock.addEventListener('click', () => void doUnlock(true));

  form.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    await doUnlock(false);
  });

  root.append(form, dialog);
  pass.focus();
}
