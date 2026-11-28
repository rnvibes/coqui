import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { startAurora } from './aurora.js';
import { showBackups } from './backups.js';
import { el, icon } from './dom.js';
import { applySettings } from './settings.js';

let stopAurora = null;

/** Strip common vault extensions for a cleaner display name while keeping the full path underneath. */
function displayName(name) {
  const cleaned = name.replace(/(\.vault)?\.db$/i, '').replace(/\.coqui$/i, '');
  return cleaned || name;
}

/** First visible letter/digit for the user-like avatar badge. */
function avatarInitial(name) {
  const m = displayName(name).match(/[\p{L}\p{N}]/u);
  return m ? m[0].toUpperCase() : 'V';
}

/** Stable, muted hue (in the teal-to-violet/blue-to-indigo range) per vault name. */
function avatarHue(name) {
  let h = 2166136261;
  for (let i = 0; i < name.length; i++) {
    h ^= name.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return 165 + (Math.abs(h) % 135); // 165° (teal) .. 300° (violet)
}

/** Shorten a path for display by collapsing the user's home prefix when recognizable. */
function compactPath(path) {
  return path.replace(/^\/Users\/[^/]+/, '~').replace(/^\/home\/[^/]+/, '~');
}

/**
 * The login screen: a slow WebGL aurora behind a glassmorphic user-picker card
 * with known vaults, passphrase unlock, safe mode, New, Open file, and Backups.
 */
export async function showLogin(root, onOpened, selected = null, notice = '') {
  // The login screen has the default theme, not the one a vault locked a moment ago chose.
  applySettings([]);
  if (stopAurora) {
    stopAurora();
    stopAurora = null;
  }

  const vaults = await invoke('list_vaults');
  root.replaceChildren();

  const screen = el('div', '', { className: 'login-screen' });
  screen.setAttribute('data-tauri-drag-region', ''); // its background moves the window
  const canvas = el('canvas', '', { className: 'login-aurora' });
  canvas.setAttribute('aria-hidden', 'true');

  const card = el('form', '', { className: 'login-card' });

  const header = el('header', '', { className: 'login-header' });
  header.append(el('h1', 'Coqui', { className: 'login-brand' }));
  header.append(el('p', 'Select a vault to unlock', { className: 'login-subtitle' }));
  card.append(header);

  const list = el('div', '', { className: 'login-vaults' });
  list.setAttribute('role', 'radiogroup');
  list.setAttribute('aria-label', 'Vaults');

  const firstUsable = vaults.find((v) => v.exists);
  const chosen = selected ?? firstUsable?.path ?? null;

  const pass = el('input', '', {
    type: 'password',
    name: 'passphrase',
    className: 'login-pass',
    placeholder: 'Passphrase',
    autocomplete: 'off',
  });
  pass.setAttribute('aria-label', 'Passphrase');

  for (const v of vaults) {
    const row = el('div', '', { className: `login-vault${v.exists ? '' : ' is-missing'}` });
    const label = el('label', '', { className: 'login-vault-pick' });
    const radio = el('input', '', {
      type: 'radio',
      name: 'vault',
      value: v.path,
      checked: v.path === chosen,
      disabled: !v.exists,
      className: 'login-vault-radio',
    });

    const avatar = el('span', avatarInitial(v.name), { className: 'login-avatar' });
    avatar.style.setProperty('--avatar-hue', String(avatarHue(v.name)));
    avatar.setAttribute('aria-hidden', 'true');

    const meta = el('span', '', { className: 'login-vault-meta' });
    const nameRow = el('span', displayName(v.name), { className: 'login-vault-name' });
    if (!v.exists) {
      nameRow.append(' ', el('span', 'missing', { className: 'login-vault-badge' }));
    }
    const pathEl = el('small', compactPath(v.path), { className: 'login-vault-path', title: v.path });
    meta.append(nameRow, pathEl);

    label.append(radio, avatar, meta);
    if (v.exists) {
      label.addEventListener('click', () => {
        // After picking a vault with the mouse, jump straight to the passphrase field.
        queueMicrotask(() => pass.focus());
      });
    }

    const remove = el('button', '', {
      type: 'button',
      className: 'login-vault-remove',
      title: 'Remove from list',
    });
    remove.setAttribute('aria-label', `Remove ${v.name} from list`);
    remove.append(icon('x'));
    remove.addEventListener('click', async () => {
      await invoke('forget_vault', { path: v.path });
      showLogin(root, onOpened);
    });

    row.append(label, remove);
    list.append(row);
  }
  card.append(list);

  const auth = el('div', '', { className: 'login-auth' });
  const passRow = el('div', '', { className: 'login-pass-row' });
  const unlock = el('button', 'Unlock', { type: 'submit', className: 'login-unlock' });
  passRow.append(pass, unlock);

  const authMeta = el('div', '', { className: 'login-auth-meta' });
  const safeUnlock = el('button', 'Safe mode', {
    type: 'button',
    className: 'login-safe',
    title: 'Unlock without running scripts',
  });
  authMeta.append(safeUnlock);
  auth.append(passRow, authMeta);
  card.append(auth);

  const error = el('p', notice, {
    role: 'alert',
    className: `login-status${notice ? ' is-notice' : ''}`,
  });
  card.append(error);

  const footer = el('div', '', { className: 'login-footer' });
  const fresh = el('button', 'New', { type: 'button', className: 'login-action' });
  fresh.addEventListener('click', async () => onOpened(await invoke('new_scratch')));

  const openFile = el('button', 'Open file…', { type: 'button', className: 'login-action' });
  openFile.addEventListener('click', async () => {
    const path = await open({ multiple: false, directory: false });
    if (!path) return;
    try {
      await invoke('add_vault', { path });
      showLogin(root, onOpened, path);
    } catch (e) {
      error.className = 'login-status is-error';
      error.textContent = String(e);
    }
  });

  const backups = el('button', 'Backups…', { type: 'button', className: 'login-action' });
  const dialog = el('dialog', '', { className: 'login-dialog' });
  backups.addEventListener('click', () =>
    void showBackups(dialog, (path) => showLogin(root, onOpened, path, `Restored as ${path}`)),
  );

  footer.append(fresh, openFile, backups);
  card.append(footer);

  const doUnlock = async (safeMode) => {
    const picked = card.querySelector('input[name=vault]:checked');
    if (!picked) {
      error.className = 'login-status is-error';
      error.textContent = 'Pick a vault.';
      return;
    }
    try {
      const status = await invoke('unlock_vault', { path: picked.value, passphrase: pass.value, safeMode });
      if (stopAurora) {
        stopAurora();
        stopAurora = null;
      }
      onOpened(status);
    } catch (e) {
      pass.value = '';
      error.className = 'login-status is-error';
      error.textContent = String(e);
      pass.focus();
    }
  };

  safeUnlock.addEventListener('click', () => void doUnlock(true));

  card.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    await doUnlock(false);
  });

  screen.append(canvas, card, dialog);
  root.append(screen);

  stopAurora = startAurora(canvas);
  pass.focus();
}
