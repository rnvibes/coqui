// A file dropped on the window or chosen in File ▸ Import, of any kind. The backend says where each goes (`drop_plan`):
// text is scanned and applied (`import_text_scan`, `import_text_apply`; a file the vault already holds is skipped, and
// one that differs from the note of its name is asked about here), a PDF or EPUB becomes a Library reference, a .bib or
// .nbib gives one for each of its entries, a kind
// with a routine of its own goes to `import_file`, a recording is transcribed (`import_recording`), and a binary with
// none is refused.

import { el } from './dom.js';

const baseName = (path) => path.split(/[\\/]/).pop();

/** One line saying what an import did. */
export function importSummary(applied, skipped, errors) {
  const count = (action) => applied.filter((a) => !a.error && a.action === action).length;
  const parts = [];
  const made = count('new') + count('copy');
  if (made) parts.push(`imported ${made}`);
  if (count('update')) parts.push(`updated ${count('update')}`);
  const by = (how) => applied.filter((a) => !a.error && a.by === how).length;
  if (by('model')) parts.push(`${by('model')} marked up by the model`);
  if (by('verbatim')) parts.push(`${by('verbatim')} kept verbatim`);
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

/** The files (or the folder) File ▸ Import is asked for; none when the dialog is dismissed. */
export async function choosePaths(pick, folder) {
  const chosen = await pick(folder ? { title: 'Import a folder', directory: true, multiple: false } : { title: 'Import files', multiple: true });
  return chosen == null ? [] : Array.isArray(chosen) ? chosen : [chosen];
}

/** The text files and folders among them. Resolves `{ applied, skipped, errors, same }`, or null when stopped. */
async function importText({ dialogEl, call, paths }) {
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
  return { applied, skipped, errors, same: plan.find((p) => p.status === 'same')?.title ?? null };
}

/**
 * Bring in whatever `paths` name. Resolves `{ openId, openTitle, summary }` (what to show: the first note made, else one
 * the vault already had, else neither), or null when the import was stopped at a question.
 */
export async function importPaths({ dialogEl, call, paths }) {
  const routed = await call('drop_plan', { paths });
  const applied = [];
  const errors = [];
  let skipped = 0;
  let same = null;
  const text = routed.filter((r) => r.route === 'text' || r.route === 'folder').map((r) => r.path);
  if (text.length) {
    const done = await importText({ dialogEl, call, paths: text });
    if (!done) return null;
    applied.push(...done.applied);
    errors.push(...done.errors);
    skipped += done.skipped;
    same = done.same;
  }
  for (const { path, route, reason } of routed) {
    try {
      if (route === 'refused') errors.push(`${baseName(path)}: ${reason}`);
      else if (route === 'file' || route === 'recording') {
        const note = route === 'file' ? await call('import_dropped', { path }) : await call('import_recording', { path });
        if (note.created) applied.push({ path, action: 'new', id: note.id });
        else {
          skipped++;
          same ??= note.title;
        }
      } else if (route === 'source') {
        const cite = await call('ensure_citation', { path });
        if (cite.created) applied.push({ path, action: 'new', id: (await call('open_note', { title: cite.title })).id });
        else {
          skipped++;
          same ??= cite.title;
        }
      } else if (route === 'entries') {
        const done = await call('import_reference_file', { path });
        // the first is what is opened
        for (const [at, title] of done.made.entries()) {
          applied.push({ path, action: 'new', id: at || applied.length ? null : (await call('open_note', { title })).id });
        }
        skipped += done.kept.length;
        same ??= done.kept[0] ?? null;
        errors.push(...done.errors.map((e) => `${baseName(path)}: ${e}`));
      }
    } catch (e) {
      errors.push(`${baseName(path)}: ${e}`);
    }
  }
  const openId = applied.find((a) => !a.error && a.id)?.id ?? null;
  return { openId, openTitle: openId ? null : same, summary: importSummary(applied, skipped, errors) };
}
