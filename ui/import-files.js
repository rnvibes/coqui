// File ▸ Import File and File ▸ Import Folder: text files (Rana, plain text, Markdown, Org) become notes titled by their
// file names. The backend says what each file would be (`import_text_scan`); a file the vault already holds as it is,
// is skipped; one that differs from the note of its name is asked about here, to update that note or keep both as a
// copy (`Name 1`, `Name 2`, ...); then it is done (`import_text_apply`).

import { el } from './dom.js';

/** What the file dialog offers. */
export const TEXT_EXTENSIONS = ['rana', 'txt', 'text', 'md', 'markdown', 'org'];

const baseName = (path) => path.split(/[\\/]/).pop();

/** One line saying what an import did. */
export function importSummary(applied, skipped, errors) {
  const count = (action) => applied.filter((a) => !a.error && a.action === action).length;
  const parts = [];
  const made = count('new') + count('copy');
  if (made) parts.push(`imported ${made}`);
  if (count('update')) parts.push(`updated ${count('update')}`);
  if (skipped) parts.push(`skipped ${skipped} already in the vault`);
  const failed = [...errors, ...applied.filter((a) => a.error).map((a) => `${baseName(a.path)}: ${a.error}`)];
  if (failed.length) parts.push(`${failed.length} failed (${failed.join('; ')})`);
  if (!parts.length) return 'Nothing to import.';
  const text = parts.join(', ');
  return text[0].toUpperCase() + text.slice(1) + '.';
}

/** A file different from the note of its name: resolves `{ action: 'update' | 'copy' | 'skip', rest }`, or null to
 *  stop the import (Esc). `rest` is whether to do the same for the files still to be asked about. */
function askChanged(dialogEl, plan, remaining) {
  return new Promise((resolve) => {
    const form = el('form', '', { method: 'dialog' });
    const update = el('button', 'Update', { type: 'button', title: `Replace the text of "${plan.title}" with the file's` });
    const copy = el('button', `Copy as "${plan.copy_title}"`, { type: 'button', title: 'Keep the note as it is, and make the file a note of its own' });
    const skip = el('button', 'Skip', { type: 'button' });
    const rest = el('input', '', { type: 'checkbox' });
    let settled = false;
    const finish = (action) => {
      if (settled) return;
      settled = true;
      resolve(action && { action, rest: rest.checked });
      if (dialogEl.open) dialogEl.close();
    };
    update.hidden = !plan.can_update;
    update.addEventListener('click', () => finish('update'));
    copy.addEventListener('click', () => finish('copy'));
    skip.addEventListener('click', () => finish('skip'));
    const text = plan.can_update
      ? `${baseName(plan.path)} differs from the note "${plan.title}". Update the note with the file, or keep both?`
      : `${baseName(plan.path)} differs from the note "${plan.title}", which can't be changed from a file. Keep the file as a copy?`;
    form.append(el('h2', `"${plan.title}" is already in the vault`), el('p', text));
    if (remaining > 0) {
      const label = el('label', '');
      label.append(rest, ` Do the same for the ${remaining} other file${remaining === 1 ? '' : 's'} that differ`);
      const line = el('p', '');
      line.append(label);
      form.append(line);
    }
    form.append(update, ' ', copy, ' ', skip);
    form.addEventListener('submit', (e) => e.preventDefault());
    dialogEl.addEventListener('close', () => finish(null), { once: true });
    dialogEl.replaceChildren(form);
    dialogEl.showModal();
    (plan.can_update ? update : copy).focus();
  });
}

/**
 * Ask for a file (or several) or a folder, and import it. Resolves `{ applied, summary }`, or null when nothing was
 * chosen or the import was stopped.
 */
export async function importFiles({ dialogEl, call, pick, folder }) {
  const chosen = await pick(
    folder
      ? { title: 'Import a folder', directory: true, multiple: false }
      : { title: 'Import files', multiple: true, filters: [{ name: 'Text, Rana, Markdown or Org', extensions: TEXT_EXTENSIONS }] },
  );
  const paths = chosen == null ? [] : Array.isArray(chosen) ? chosen : [chosen];
  if (!paths.length) return null;
  const plan = await call('import_text_scan', { paths });
  const items = [];
  const errors = [];
  let skipped = 0;
  const changed = plan.filter((p) => p.status === 'changed');
  let always = null; // the answer given for the rest
  for (const p of plan) {
    if (p.status === 'error') errors.push(`${baseName(p.path)}: ${p.error}`);
    else if (p.status === 'same') skipped++;
    else if (p.status === 'new') items.push({ path: p.path, action: 'new', title: p.title });
    else {
      let action = always;
      if (action === 'update' && !p.can_update) action = 'copy';
      if (!action) {
        const answer = await askChanged(dialogEl, p, changed.length - changed.indexOf(p) - 1);
        if (!answer) return null;
        action = answer.action;
        if (answer.rest) always = action;
      }
      if (action === 'skip') skipped++;
      else items.push({ path: p.path, action, title: p.title });
    }
  }
  const applied = items.length ? await call('import_text_apply', { items }) : [];
  // a file asked for alone and already in the vault is opened, as one just imported is
  const same = plan.length === 1 && plan[0].status === 'same' ? plan[0].title : null;
  return { applied, same, summary: importSummary(applied, skipped, errors) };
}
