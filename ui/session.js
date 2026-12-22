// The application shell switches vaults through a single dropdown. Each page stays mounted in an iframe so its editor, undo
// history, navigation and module state survive tab changes. Rust owns the actual vault connections.
import { invoke, listen } from './bridge.js';
import { el } from './dom.js';

export async function showSession(root) {
  document.documentElement.dataset.sessionShell = '';
  const pages = el('div', '', { className: 'vault-pages' });
  const message = el('p', '', { className: 'session-message', role: 'alert', hidden: true });
  const modal = el('dialog', '', { className: 'session-dialog' });
  root.replaceChildren(pages, message, modal);
  const frames = new Map();
  const frameObservers = new Map();
  const THEME_VARS = [
    '--bg-surface', '--bg-hatch', '--text-main', '--text-muted', '--border-subtle', '--accent', '--edge-shadow', '--font-system',
    '--aurora-1', '--aurora-2', '--aurora-3', '--aurora-strength', '--aurora-speed', '--aurora-width',
  ];
  // Sync the active vault's theme tokens so shell dialogs match the page below them.
  function syncVaultTheme(frame) {
    const win = frame.contentWindow;
    const doc = frame.contentDocument;
    if (!win || !doc?.documentElement) return;
    const cs = win.getComputedStyle(doc.documentElement);
    const target = document.documentElement.style;
    if (cs.colorScheme) target.colorScheme = cs.colorScheme;
    for (const name of THEME_VARS) {
      const val = cs.getPropertyValue(name).trim();
      if (val) target.setProperty(name, val);
      else target.removeProperty(name);
    }
  }
  function watchTheme(frame) {
    const doc = frame.contentDocument;
    if (!doc) return;
    doc.documentElement.dataset.vaultPage = '';
    const update = () => { if (!frame.hidden) syncVaultTheme(frame); };
    const changes = new MutationObserver(update);
    if (doc.head) changes.observe(doc.head, { childList: true, subtree: true, characterData: true });
    changes.observe(doc.documentElement, { attributes: true, attributeFilter: ['style', 'data-theme'] });
    frameObservers.get(frame)?.();
    frameObservers.set(frame, () => changes.disconnect());
    update();
  }
  let state = { tabs: [], active: null };
  let refreshing = Promise.resolve();
  const report = (error) => { message.textContent = String(error); message.hidden = false; };
  const canTransfer = () => state.tabs.filter((t) => t.mode !== 'none').length >= 2;
  const broadcastState = () => {
    const msg = { type: 'coqui:session-state', canTransfer: canTransfer() };
    for (const frame of frames.values()) frame.contentWindow?.postMessage(msg, location.origin);
  };

  const refresh = () => {
    refreshing = refreshing.then(async () => {
      state = await invoke('session_tabs');
      for (const tab of state.tabs) {
        let frame = frames.get(tab.id);
        if (!frame) {
          frame = el('iframe', '', { className: 'vault-page', title: tab.name, src: `./index.html?vault=${encodeURIComponent(tab.id)}` });
          frame.dataset.vault = tab.id;
          frame.addEventListener('load', () => {
            watchTheme(frame);
            frame.contentWindow?.postMessage({ type: 'coqui:session-state', canTransfer: canTransfer() }, location.origin);
          });
          frames.set(tab.id, frame);
          pages.append(frame);
        }
        frame.hidden = tab.id !== state.active;
        frame.title = tab.name;
        if (!frame.hidden) syncVaultTheme(frame);
      }
      for (const [id, frame] of frames) {
        if (!state.tabs.some((t) => t.id === id)) { frameObservers.get(frame)?.(); frameObservers.delete(frame); frame.remove(); frames.delete(id); }
      }
      broadcastState();
    }).catch(report);
    return refreshing;
  };
  async function choose(id) {
    try { await invoke('session_select', { id }); await refresh(); frames.get(id)?.contentWindow?.focus(); }
    catch (e) { report(e); }
  }
  async function fresh() {
    const id = await invoke('session_new_tab');
    await refresh();
    return id;
  }
  async function prepare(id) { return (await frames.get(id)?.contentWindow?.coquiPage?.prepare()) !== false; }

  function confirm(title, text, action = 'Discard') {
    return new Promise((resolve) => {
      modal.replaceChildren(el('h2', title), el('p', text));
      const buttons = el('div', '', { className: 'dialog-actions' });
      const cancel = el('button', 'Cancel', { type: 'button', autofocus: true });
      const accept = el('button', action, { type: 'button' });
      const done = (yes) => { modal.close(); modal.oncancel = null; resolve(yes); };
      cancel.onclick = () => done(false);
      accept.onclick = () => done(true);
      modal.oncancel = (e) => { e.preventDefault(); done(false); };
      buttons.append(cancel, accept);
      modal.append(buttons);
      modal.showModal();
      cancel.focus();
    });
  }
  async function closeTab(tab) {
    if (!(await prepare(tab.id))) return;
    const latest = (await invoke('session_tabs')).tabs.find((t) => t.id === tab.id);
    if (!latest) return;
    const discard = latest.mode === 'scratch' && latest.notes > 0;
    if (discard && !(await confirm('Close scratch vault?', 'These notes exist only in memory. Cancel to save the vault or transfer its notes. Closing discards them.', 'Discard and close'))) return;
    await invoke('session_close', { id: tab.id, discard });
    await refresh();
    if (!state.tabs.length) await fresh();
  }

  async function showTransfer() {
    if (!state.active || !(await prepare(state.active))) return;
    const source = state.active;
    const notes = (await invoke('list_notes', { vaultId: source })).filter((n) => !n.id.startsWith('builtin:'));
    modal.replaceChildren(el('h2', 'Transfer notes'), el('p', 'Links and scripts keep their references by title. Select related notes and images together when they belong in the destination.'));
    const destination = el('select', '', { ariaLabel: 'Destination vault' });
    for (const tab of state.tabs.filter((t) => t.id !== source && t.mode !== 'none')) destination.append(el('option', tab.name, { value: tab.id }));
    const list = el('div', '', { className: 'transfer-notes' });
    for (const note of notes) {
      const label = el('label');
      label.append(el('input', '', { type: 'checkbox', value: note.id }), el('span', note.label || note.title));
      list.append(label);
    }
    const error = el('p', '', { role: 'alert' });
    const controls = el('div', '', { className: 'dialog-actions' });
    const cancel = el('button', 'Cancel', { type: 'button' });
    const copy = el('button', 'Copy', { type: 'button' });
    const move = el('button', 'Move', { type: 'button' });
    const send = async (moveNotes) => {
      const ids = [...list.querySelectorAll('input:checked')].map((i) => i.value);
      if (!ids.length) { error.textContent = 'Select at least one note.'; return; }
      copy.disabled = move.disabled = cancel.disabled = true;
      try {
        await invoke('session_transfer', { source, destination: destination.value, ids, moveNotes });
        modal.close();
        await refresh();
      } catch (e) { error.textContent = String(e); }
      finally { copy.disabled = move.disabled = cancel.disabled = false; }
    };
    cancel.onclick = () => modal.close();
    copy.onclick = () => void send(false);
    move.onclick = () => void send(true);
    controls.append(cancel, copy, move);
    modal.append(destination, list, error, controls);
    modal.showModal();
  }

  async function shortcutSettings() {
    let status = await invoke('capture_status');
    modal.replaceChildren(el('h2', 'Quick Capture'));
    // ⌥C: a hotkey the system gives to Coqui alone, so it needs no permission
    const hotkeyLabel = el('label', '', { className: 'shortcut-switch' });
    const hotkey = el('input', '', { type: 'checkbox', checked: status.hotkey });
    hotkeyLabel.append(hotkey, el('span', '⌥C from any app'));
    const hotkeyFeedback = el('p');
    const paintHotkey = () => {
      hotkeyFeedback.textContent = status.hotkey_error
        ? status.hotkey_error
        : status.hotkey ? '⌥C opens capture; pressed again in capture, it goes to Coqui. ⌥C no longer types ç.' : '⌥C types ç as usual.';
    };
    hotkey.onchange = async () => {
      try { status = await invoke('capture_hotkey', { enabled: hotkey.checked }); paintHotkey(); }
      catch (e) { hotkeyFeedback.textContent = String(e); }
    };
    modal.append(hotkeyLabel, hotkeyFeedback);
    paintHotkey();
    const label = el('label', '', { className: 'shortcut-switch' });
    const enabled = el('input', '', { type: 'checkbox', checked: status.enabled, disabled: !status.supported });
    label.append(enabled, el('span', 'Double-tap Option outside Coqui'));
    const feedback = el('p');
    const paint = () => {
      feedback.textContent = !status.supported ? 'The global gesture is available on macOS. Quick Capture still works from the app.'
        : !status.enabled ? 'Enable to capture while Coqui is running, even with its main window closed.'
        : !status.permission ? 'Allow Coqui in System Settings → Privacy & Security → Input Monitoring, then retry.'
        : !status.listening ? 'Permission is available. Retry to start the listener.' : 'Double-Option is enabled. Coqui’s editor keeps its existing formatter gesture.';
    };
    const retry = el('button', 'Retry', { type: 'button' });
    const update = async () => {
      try { status = await invoke('capture_shortcut', { enabled: enabled.checked }); paint(); paintHotkey(); }
      catch (e) { feedback.textContent = String(e); }
    };
    enabled.onchange = update;
    retry.onclick = update;
    const close = el('button', 'Done', { type: 'button' });
    close.onclick = () => modal.close();
    modal.append(label, feedback, el('p', 'If Claude Desktop uses double-Option, disable or remap its Quick access shortcut in its settings.'), retry, close);
    paint();
    modal.showModal();
  }

  let quitting = false;
  async function quit() {
    if (quitting) return;
    quitting = true;
    try {
      for (const tab of state.tabs) if (!(await prepare(tab.id))) { await choose(tab.id); return; }
      try { await invoke('session_quit', { discard: false }); }
      catch (e) {
        if (await confirm('Quit Coqui?', `${e} Cancel to save or transfer your notes.`, 'Discard and quit')) await invoke('session_quit', { discard: true });
      }
    } finally { quitting = false; }
  }
  // The first close or Quit logs out of every vault open, to the login screen (the next one quits; Rust decides which).
  // Each page saves its note on show and closes its own vault; a scratch vault with notes asks first, on show, and
  // Cancel stops there.
  let loggingOut = false;
  async function logOut() {
    if (loggingOut || quitting) return;
    loggingOut = true;
    const onShow = state.active;
    try {
      const open = (await invoke('session_tabs')).tabs.filter((t) => t.mode !== 'none');
      open.sort((a, b) => (b.id === onShow) - (a.id === onShow));
      for (const tab of open) {
        const discard = tab.mode === 'scratch' && tab.notes === 0;
        const page = frames.get(tab.id)?.contentWindow?.coquiPage;
        if (page?.logout) {
          if (!discard && tab.id !== state.active) await choose(tab.id);
          if (!(await page.logout({ discard }))) return;
        } else {
          // a page that is not drawn yet has nothing unsaved; it is drawn again at the login screen
          if (!discard && tab.mode === 'scratch' && !(await confirm('Discard this scratch vault?', 'This scratch vault exists only in memory and will be lost.'))) return;
          await invoke('lock', { vaultId: tab.id });
          frames.get(tab.id)?.contentWindow?.location.reload();
        }
      }
      await refresh();
      if (onShow && onShow !== state.active && state.tabs.some((t) => t.id === onShow)) await choose(onShow);
    } finally { loggingOut = false; }
  }
  await listen('session:changed', refresh);
  await listen('session:quit-requested', () => void quit().catch(report));
  await listen('session:logout-requested', () => void logOut().catch(report));
  window.addEventListener('message', (event) => {
    if (event.origin !== location.origin) return;
    const { type, action } = event.data || {};
    if (type === 'coqui:vault-changed') void refresh();
    else if (type === 'coqui:session-state-request') {
      event.source?.postMessage({ type: 'coqui:session-state', canTransfer: canTransfer() }, location.origin);
    } else if (type === 'coqui:session-action') {
      if (action === 'capture') void invoke('capture_open').catch(report);
      else if (action === 'transfer' && canTransfer()) void showTransfer().catch(report);
      else if (action === 'shortcut') void shortcutSettings().catch(report);
    }
  });
  document.addEventListener('paste', (e) => {
    if (e.defaultPrevented || modal.open || document.querySelector('dialog[open]')) return;
    const pasteImage = state.active && frames.get(state.active)?.contentWindow?.coquiPage?.pasteImage;
    if (!pasteImage) return;
    const items = [...(e.clipboardData?.items || [])];
    const imgItem = items.find((it) => it.kind === 'file' && it.type.startsWith('image/'));
    const file = imgItem?.getAsFile() || [...(e.clipboardData?.files || [])].find((f) => f.type.startsWith('image/'));
    if (file) {
      e.preventDefault();
      void pasteImage(file);
      return;
    }
    const plain = e.clipboardData?.getData('text/plain') || '';
    if (!plain) {
      e.preventDefault();
      void pasteImage(null);
    }
  });
  await refresh();
  if (!state.tabs.length && !state.capture_launch) await fresh();
}
