import '@phosphor-icons/web/regular';
import { invoke } from './bridge.js';
import { showLogin } from './login.js';
import { showNote } from './note.js';
import { setContentTypes } from './content-types.js';
import { showFullScreenError } from './full-screen-error.js';
import { setUpTitleBar } from './titlebar.js';
import { currentVault } from './bridge.js';
import { showSession } from './session.js';
import { scopeOf } from './ui-state.js';
import { uiStore } from './ui-store.js';

const root = document.getElementById('app');
setUpTitleBar();

/** The state the page was left in is read before the vault's page is drawn, so that it is drawn as it was left. */
async function remembered(status) {
  await uiStore.load(scopeOf(status, currentVault()));
  return status;
}

/** With no vaults on the list there is no login page: straight into a scratch vault. */
async function start(notice = '') {
  try {
    setContentTypes(await invoke('content_types'));
    if (currentVault()) {
      const status = await invoke('status');
      if (status.mode !== 'none') {
        await remembered(status);
        window.coquiPage = showNote(root, status, start, notice);
      } else {
        window.coquiPage?.dispose();
        window.coquiPage = null;
        showLogin(root, async (status) => { await remembered(status); window.coquiPage = showNote(root, status, start, status.warning ?? ''); window.parent.postMessage({ type: 'coqui:vault-changed' }, location.origin); }, null, notice);
      }
      return;
    }
    const vaults = await invoke('list_vaults');
    if (vaults.length === 0) {
      window.coquiPage = showNote(root, await remembered(await invoke('new_scratch')), start, notice);
    } else {
      showLogin(root, async (status) => { window.coquiPage = showNote(root, await remembered(status), start, status.warning ?? ''); }, null, notice);
    }
  } catch (e) {
    showFullScreenError(root, e);
  }
}

/** The second pane of a split: the page again, in a frame of the first's (panes.js). */
async function startPane() {
  document.documentElement.dataset.vaultPage = '';
  document.documentElement.dataset.pane = '';
  const first = window.parent.coquiPage.forPane;
  try {
    setContentTypes(await invoke('content_types'));
    window.coquiPage = showNote(root, await invoke('status'), () => {}, '', null, first);
    first.attach(window.coquiPage, window.frameElement);
  } catch (e) {
    showFullScreenError(root, e);
  }
}

const params = new URLSearchParams(location.search);
if (params.has('capture')) {
  import('./quick-capture.js').then(({ startCapture }) => startCapture(root));
} else if (params.has('pane')) {
  startPane();
} else if (currentVault() || location.pathname.includes('/harness/')) {
  start();
} else {
  showSession(root).catch((e) => showFullScreenError(root, e));
}
