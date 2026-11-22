// Frontend actions for the Browser (Chromium CDP) sidebar panel.
// Handles `data-chromium-action`, `data-chromium-tab`, `data-chromium-copy`, and mounts the
// interactive `select-elements` form (with a CodeMirror Scheme `:where` editor) in `sidebar.chromium`.

import { EditorState } from '@codemirror/state';
import { EditorView, placeholder } from '@codemirror/view';
import { el } from './dom.js';
import { languageFor } from './lang/language.js';

let activeCodeView = null;
let selectWidget = null;
const selectState = {
  selector: '',
  asMode: 'text',
  limit: '',
  whereExpr: '',
};

function dropCodeView() {
  activeCodeView?.destroy();
  activeCodeView = null;
}

/** Read the port number from the panel's port input, or null for auto/default. */
function readPort(panel) {
  const input = panel.querySelector('[data-chromium-port]');
  const n = input ? Number.parseInt(input.value, 10) : NaN;
  return Number.isInteger(n) && n >= 1 && n <= 65535 ? n : null;
}

/** Display a `ChromiumViewOut` payload (`rana` or syntax-highlighted `scheme`) in the main pane. */
function renderInMain(view, { showMain, setMessage }) {
  if (!showMain || !view) return;
  dropCodeView();

  const copyCallBtn = view.call
    ? `<a href="#" role="button" class="chromium-btn" data-chromium-copy-call="1">Copy Call</a>`
    : '';
  const copyOutLabel = view.kind === 'rana' ? 'Copy Rana' : 'Copy Scheme';
  const bodyHtml =
    view.kind === 'rana'
      ? `<div class="chromium-main-rana">${view.html}</div>`
      : `<div class="chromium-code-view"></div>`;

  const headerHtml = `<div class="chromium-main-bar"><span class="chromium-main-title"></span><div class="chromium-main-actions">${copyCallBtn}<a href="#" role="button" class="chromium-btn" data-chromium-copy-out="1">${copyOutLabel}</a></div></div>${bodyHtml}`;

  const page = showMain(headerHtml, {
    kind: 'chromium',
    title: view.title || view.url || 'Browser',
    onClick: (e) => {
      const callBtn = e.target.closest?.('[data-chromium-copy-call]');
      if (callBtn) {
        e.preventDefault();
        navigator.clipboard
          ?.writeText(view.call || '')
          .then(() => setMessage(`Copied ${view.call}`))
          .catch(() => {});
        return;
      }
      const outBtn = e.target.closest?.('[data-chromium-copy-out]');
      if (outBtn) {
        e.preventDefault();
        navigator.clipboard
          ?.writeText(view.source || '')
          .then(() => setMessage('Copied to clipboard'))
          .catch(() => {});
      }
    },
  });

  const titleEl = page.querySelector('.chromium-main-title');
  if (titleEl) titleEl.textContent = view.title || view.url || 'Browser';

  if (view.kind === 'scheme') {
    const host = page.querySelector('.chromium-code-view');
    if (host) {
      const state = EditorState.create({
        doc: view.source || '',
        extensions: [
          EditorState.readOnly.of(true),
          EditorView.editable.of(false),
          EditorView.lineWrapping,
          languageFor('text/x-scheme'),
        ],
      });
      activeCodeView = new EditorView({ state, parent: host });
    }
  }
}

/**
 * Mount (or re-mount) the interactive `select-elements` form into `[data-mount="chromium-select"]`.
 * Preserves user input across sidebar refreshes and disables Run when disconnected or 0 tabs.
 */
export function mountChromiumSelect(mountEl, { call, showMain, setMessage }) {
  const canRun = mountEl.dataset.chromiumCanRun === 'true';
  const tabLabel = mountEl.dataset.chromiumTabLabel || 'Tab 1';

  if (selectWidget) {
    selectWidget.whereView.destroy();
    selectWidget = null;
  }

  const form = el('form', '', { className: 'chromium-select-form' });

  const selInput = el('input', '', {
    type: 'text',
    className: 'chromium-select-input',
    placeholder: 'CSS selector (e.g. .body, article p)',
    value: selectState.selector,
    autocomplete: 'off',
    spellcheck: false,
    'aria-label': 'CSS selector',
  });
  selInput.addEventListener('input', () => {
    selectState.selector = selInput.value;
  });
  selInput.addEventListener('keydown', (e) => e.stopPropagation());

  const paramsRow = el('div', '', { className: 'chromium-select-row' });

  const asSelect = el('select', '', { className: 'chromium-select-as', 'aria-label': ':as format' });
  for (const [val, label] of [
    ['html', ':as html'],
    ['sexpr', ':as sexpr'],
    ['text', ':as text'],
  ]) {
    const opt = el('option', label, { value: val });
    if (val === selectState.asMode) opt.selected = true;
    asSelect.append(opt);
  }
  asSelect.addEventListener('change', () => {
    selectState.asMode = asSelect.value;
  });

  const limitInput = el('input', '', {
    type: 'number',
    min: '0',
    className: 'chromium-select-limit',
    placeholder: ':limit',
    value: selectState.limit,
    'aria-label': ':limit',
  });
  limitInput.addEventListener('input', () => {
    selectState.limit = limitInput.value;
  });
  limitInput.addEventListener('keydown', (e) => e.stopPropagation());

  paramsRow.append(asSelect, limitInput);

  const whereLabel = el('div', ':where (optional Scheme lambda)', { className: 'chromium-where-label' });
  const whereHost = el('div', '', { className: 'chromium-where-editor' });
  const whereView = new EditorView({
    state: EditorState.create({
      doc: selectState.whereExpr,
      extensions: [
        languageFor('text/x-scheme'),
        placeholder('(lambda (el) ...)'),
        EditorView.lineWrapping,
        EditorView.updateListener.of((u) => {
          if (u.docChanged) selectState.whereExpr = u.state.doc.toString();
        }),
        EditorView.domEventHandlers({
          keydown(e) {
            e.stopPropagation();
            return false;
          },
        }),
      ],
    }),
    parent: whereHost,
  });

  const runBtn = el('button', canRun ? `Run (${tabLabel})` : 'Run (No tab)', {
    type: 'submit',
    className: 'chromium-select-run',
    disabled: !canRun,
    title: canRun
      ? `Run (chromium:select-elements ...) on ${tabLabel}`
      : 'Connect to Chromium with an open tab to run',
  });

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    if (!canRun) return;
    const selector = selInput.value.trim();
    if (!selector) {
      setMessage('Enter a CSS selector (e.g. .body)');
      selInput.focus();
      return;
    }
    const rawLim = limitInput.value.trim();
    const limit = rawLim === '' ? null : Number.parseInt(rawLim, 10);
    if (limit !== null && (!Number.isInteger(limit) || limit < 0)) {
      setMessage(':limit must be a non-negative integer');
      return;
    }
    const whereExpr = whereView.state.doc.toString().trim() || null;
    runBtn.disabled = true;
    try {
      const view = await call('chromium_run_select_elements', {
        selector,
        asMode: asSelect.value,
        limit,
        whereExpr,
      });
      renderInMain(view, { showMain, setMessage });
    } catch (err) {
      setMessage(String(err));
    } finally {
      runBtn.disabled = !canRun;
    }
  });

  form.append(selInput, paramsRow, whereLabel, whereHost, runBtn);
  mountEl.replaceChildren(form);
  selectWidget = { whereView };
}

export async function handleChromiumClick(target, { panel, call, refresh, onOpen, showMain, setMessage }) {
  if (target.dataset.chromiumCopy) {
    const expr = target.dataset.chromiumCopy;
    try {
      await navigator.clipboard.writeText(expr);
      setMessage(`Copied ${expr}`);
    } catch {
      setMessage(expr);
    }
    return;
  }

  if (target.dataset.chromiumTab) {
    try {
      await call('chromium_select_tab', { targetId: target.dataset.chromiumTab });
      const view = await call('chromium_view_rana');
      renderInMain(view, { showMain, setMessage });
      await refresh();
    } catch (e) {
      setMessage(String(e));
    }
    return;
  }

  const action = target.dataset.chromiumAction;
  if (!action) return;

  try {
    switch (action) {
      case 'connect': {
        const port = readPort(panel);
        const st = await call('chromium_connect', { port });
        setMessage(st.browser ? `Connected to ${st.browser} on :${st.port}` : `Connected on :${st.port}`);
        break;
      }
      case 'launch': {
        const port = readPort(panel);
        setMessage('Connecting or launching Chromium…');
        const st = await call('chromium_launch', { port });
        setMessage(st.browser ? `Connected to ${st.browser} on :${st.port}` : `Connected on :${st.port}`);
        break;
      }
      case 'disconnect': {
        dropCodeView();
        await call('chromium_disconnect');
        setMessage('Disconnected from Chromium');
        break;
      }
      case 'refresh': {
        await call('chromium_refresh_tabs');
        break;
      }
      case 'inspect-meta': {
        await call('chromium_inspect_meta');
        break;
      }
      case 'view-rana': {
        const view = await call('chromium_view_rana');
        renderInMain(view, { showMain, setMessage });
        break;
      }
      case 'view-ast': {
        const view = await call('chromium_view_ast');
        renderInMain(view, { showMain, setMessage });
        break;
      }
      case 'view-links': {
        const view = await call('chromium_view_links');
        renderInMain(view, { showMain, setMessage });
        break;
      }
      case 'view-images': {
        const view = await call('chromium_view_images');
        renderInMain(view, { showMain, setMessage });
        break;
      }
      case 'list-images': {
        const imgs = await call('chromium_list_images');
        setMessage(`Found ${imgs.length} image${imgs.length === 1 ? '' : 's'} on active tab`);
        break;
      }
      case 'clip': {
        const note = await call('chromium_clip_note');
        setMessage(`Clipped "${note.title}"`);
        onOpen?.(note.id);
        break;
      }
      default:
        return;
    }
    await refresh();
  } catch (e) {
    setMessage(String(e));
    await refresh();
  }
}
