import { invoke } from '@tauri-apps/api/core';
import { save } from '@tauri-apps/plugin-dialog';
import { el } from './dom.js';

/** Where a backup is offered to be restored: beside the vault, under a name that says when it was made. */
export function restoredName(vault, made) {
  const [, folder, name] = /^(.*[\\/])?([^\\/]*)$/.exec(vault);
  const dot = name.indexOf('.', 1);
  const [stem, ending] = dot < 0 ? [name, ''] : [name.slice(0, dot), name.slice(dot)];
  return `${folder ?? ''}${stem} ${made.slice(0, 16).replace('T', ' ').replace(':', '')}${ending}`;
}

export function sizeText(bytes) {
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

const whenText = (made) => new Date(made).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });

/** The backups of every vault, in `dialog`. `onRestored(path)` is told of a vault made from one. */
export async function showBackups(dialog, onRestored) {
  const said = el('p', '', { role: 'alert' });
  const body = el('div');
  const close = el('button', 'Close', { type: 'button' });
  close.addEventListener('click', () => dialog.close());

  const restore = async (set, b) => {
    try {
      const to = await save({ title: 'Restore as a new vault', defaultPath: restoredName(set.vault, b.made) });
      if (!to) return;
      await invoke('restore_backup', { file: b.file, to });
      dialog.close();
      onRestored(to);
    } catch (e) {
      said.textContent = String(e);
    }
  };

  const draw = async () => {
    const sets = await invoke('list_backups');
    body.replaceChildren();
    if (!sets.length) body.append(el('p', 'There are no backups yet. One is made when a saved vault is opened or closed, if it changed.'));
    for (const set of sets) {
      const list = el('ul');
      for (const b of set.backups) {
        const button = el('button', 'Restore…', { type: 'button' });
        button.addEventListener('click', () => void restore(set, b));
        const row = el('li');
        row.append(`${whenText(b.made)}, ${sizeText(b.bytes)} `, button);
        list.append(row);
      }
      // asked again in place: the second press is the one that deletes
      const drop = el('button', 'Delete these backups', { type: 'button' });
      let asked = false;
      drop.addEventListener('click', async () => {
        if (!asked) {
          asked = true;
          drop.textContent = `Delete ${set.backups.length} for good? This cannot be undone`;
          return;
        }
        try {
          await invoke('delete_backups', { vault: set.vault });
          await draw();
        } catch (e) {
          said.textContent = String(e);
        }
      });
      drop.addEventListener('blur', () => {
        asked = false;
        drop.textContent = 'Delete these backups';
      });
      body.append(el('h3', set.vault), list, drop);
    }
  };

  dialog.replaceChildren(
    el('h2', 'Backups'),
    el('p', 'A backup is restored as a new vault file, opened with the passphrase the vault had then. Nothing is written over.'),
    body,
    said,
    close,
  );
  try {
    await draw();
  } catch (e) {
    said.textContent = String(e);
  }
  dialog.showModal();
  close.focus();
}
