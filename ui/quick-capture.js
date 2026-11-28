// The capture window mounts Coqui's real note page. Only the window chrome and the draft lifecycle differ.
import { invoke, listen, setVault } from './bridge.js';
import { showNote } from './note.js';
import { setContentTypes } from './content-types.js';
import { el, icon } from './dom.js';

export async function startCapture(root) {
  document.documentElement.dataset.capture = '';
  const bar = el('header', '', { className: 'capture-bar' });
  bar.setAttribute('data-tauri-drag-region', '');
  const destination = el('span', 'Quick Capture', { className: 'capture-destination' });
  const preview = el('button', 'Preview', { type: 'button', title: 'Switch between editor and rendered preview' });
  const save = el('button', 'Save', { type: 'button', title: 'Save note (⌘Enter)', className: 'capture-save' });
  const discard = el('button', '', { type: 'button', title: 'Discard draft', ariaLabel: 'Discard draft' });
  discard.append(icon('trash'));
  const close = el('button', '', { type: 'button', title: 'Hide and keep draft (⌘Esc)', ariaLabel: 'Hide and keep draft' });
  close.append(icon('x'));
  bar.append(destination, preview, discard, save, close);
  const page = el('div', '', { className: 'capture-page' });
  const error = el('p', '', { className: 'capture-error', role: 'alert', hidden: true });
  const cover = el('div', '', { className: 'capture-locked', hidden: true });
  cover.append(el('p', 'This vault is locked. Unlock it in Coqui to continue, or discard this draft.'));
  const unlock = el('button', 'Open Coqui', { type: 'button' });
  unlock.onclick = () => void invoke('session_show_main');
  cover.append(unlock);
  root.replaceChildren(bar, page, cover, error);
  let controller = null;
  let busy = null;
  let dirty = false;
  let target = null;
  let initializing = null;
  let epoch = 0;
  let dirtiness = Promise.resolve();
  const report = (e) => { error.textContent = String(e); error.hidden = false; };
  const changed = (value) => {
    if (value === dirty) return dirtiness;
    dirty = value;
    dirtiness = dirtiness.then(() => invoke('capture_dirty', { dirty: value }));
    return dirtiness;
  };
  async function initialize() {
    if (initializing) return initializing;
    initializing = (async () => {
      await invoke('capture_release');
      target = await invoke('capture_target');
      setVault(target.id);
      setContentTypes(await invoke('content_types'));
      const status = await invoke('status');
      controller?.dispose();
      controller = showNote(page, status, () => {}, '', { save: submit, hide, changed });
      destination.textContent = target.name;
      destination.title = target.mode === 'scratch' ? 'In memory — save or transfer this vault before quitting' : target.path;
      error.hidden = true;
      cover.hidden = true;
      page.hidden = false;
      save.disabled = preview.disabled = false;
      preview.textContent = 'Preview';
      controller.focus();
    })().finally(() => { initializing = null; });
    return initializing;
  }
  async function checkLock() {
    if (!target) return;
    try {
      const status = await invoke('status');
      cover.hidden = status.mode !== 'none';
      page.hidden = !cover.hidden;
      save.disabled = preview.disabled = !cover.hidden;
    } catch { cover.hidden = false; page.hidden = true; save.disabled = preview.disabled = true; }
  }
  async function focus() {
    try {
      if (busy) return;
      if (!controller || (!dirty && controller.blank())) await initialize();
      await checkLock();
      if (cover.hidden) { controller.focus(); preview.textContent = 'Preview'; }
    } catch (e) { report(e); }
  }
  function submit() {
    if (busy || !controller || !cover.hidden) return busy;
    const current = ++epoch;
    save.disabled = preview.disabled = discard.disabled = true;
    controller.setBusy(true);
    busy = (async () => {
      const ok = await controller.saveCapture();
      if (!ok || current !== epoch) return;
      await changed(false);
      await invoke('capture_release');
      await invoke('capture_hide');
      controller.dispose();
      controller = null;
      page.replaceChildren();
    })().catch(report).finally(() => {
      busy = null;
      save.disabled = preview.disabled = discard.disabled = false;
      if (controller) { controller.setBusy(false); controller.focus(); preview.textContent = 'Preview'; }
    });
    return busy;
  }
  async function hide() {
    if (!controller || controller.blank()) { await changed(false); await invoke('capture_release'); }
    await invoke('capture_hide');
  }
  preview.onclick = async () => {
    if (busy) return;
    try { const mode = await controller?.preview(); preview.textContent = mode === 'view' ? 'Edit' : 'Preview'; }
    catch (e) { report(e); }
  };
  save.onclick = submit;
  close.onclick = () => void hide().catch(report);
  discard.onclick = async () => {
    if (busy) return;
    if (dirty && discard.dataset.confirm !== 'yes') {
      discard.dataset.confirm = 'yes';
      discard.title = 'Click again to discard this draft';
      discard.classList.add('confirm-discard');
      setTimeout(() => { delete discard.dataset.confirm; discard.classList.remove('confirm-discard'); discard.title = 'Discard draft'; }, 3000);
      return;
    }
    epoch++;
    await changed(false);
    controller?.dispose();
    controller = null;
    await initialize();
  };
  document.addEventListener('click', (e) => {
    if (e.target.closest('a') && page.contains(e.target)) { e.preventDefault(); e.stopImmediatePropagation(); }
  }, true);
  await listen('capture:focus', () => void focus());
  await listen('session:changed', () => void checkLock());
  await focus();
}
