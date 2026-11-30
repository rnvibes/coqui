// The status line: status data, zero-churn DOM updates, and interactive segments.
import { el, icon } from './dom.js';

export const MODE_LABELS = {
  view: 'VIEW',
  normal: 'NORMAL',
  insert: 'INSERT',
  visual: 'VISUAL',
  'visual line': 'V-LINE',
  'visual block': 'V-BLOCK',
  replace: 'REPLACE',
};

export function countWords(text) {
  const m = String(text).match(/\S+/g);
  return m ? m.length : 0;
}

/** "Top", "Bot", or how far through the note line `line` of `lines` is. */
export function scrollPercent(line, lines) {
  if (lines <= 1) return 'All';
  if (line <= 1) return 'Top';
  if (line >= lines) return 'Bot';
  return `${Math.round(((line - 1) / (lines - 1)) * 100)}%`;
}

/** How far down a scrolled box is: "All" when it all fits, else Top, Bot or a percentage. */
export function scrollLabel(scrollTop, scrollHeight, clientHeight) {
  const room = scrollHeight - clientHeight;
  if (room <= 1) return 'All';
  if (scrollTop <= 0) return 'Top';
  if (scrollTop >= room - 1) return 'Bot';
  return `${Math.round((scrollTop / room) * 100)}%`;
}

export function estimateTokens(text) {
  const s = String(text || '').trim();
  if (!s) return 0;
  return Math.ceil(s.length / 4);
}

export function chatTokenStats(content) {
  const src = String(content || '');
  let thinkChars = 0;
  const withoutThoughts = src.replace(/<thought>([\s\S]*?)<\/thought>/gi, (_, inner) => {
    thinkChars += inner.trim().length;
    return '';
  });
  return {
    note: estimateTokens(withoutThoughts),
    think: thinkChars > 0 ? Math.ceil(thinkChars / 4) : 0,
  };
}

export function formatTokens(n) {
  if (n < 1000) return String(n);
  if (n < 10_000) return `${(n / 1000).toFixed(1).replace(/\.0$/, '')}K`;
  return `${Math.round(n / 1000)}K`;
}

/** What a chat holds, said. */
export const tokensText = (t) => `note(${formatTokens(t.note)} tok) think(${formatTokens(t.think)} tok)`;

export const TOAST_MAX = 100;
/** A toast's text, cut to TOAST_MAX characters with an ellipsis. */
export function toastText(text) {
  const t = String(text);
  return t.length > TOAST_MAX ? `${t.slice(0, TOAST_MAX - 1)}…` : t;
}

const MCP_VERBS = { created: 'created', appended: 'added to', edited: 'edited', deleted: 'deleted' };
/** What the modeline says when an MCP client wrote a note: `MCP created “Groceries”`. */
export function mcpNotice({ action, title }) {
  const verb = MCP_VERBS[action] ?? action;
  const name = String(title ?? '').trim();
  return name ? `MCP ${verb} “${name}”` : `MCP ${verb} a note`;
}

/** The two halves of the line as text. `mode` is 'view' or a Vim mode. */
export function modelineText({ mode = 'view', title = '', tags = [], scratch = false, words = 0, line = 1, col = 1, lines = 1, scroll = 'All' }) {
  const left = [MODE_LABELS[mode] || MODE_LABELS.normal, title.trim() || 'Untitled Note', ...tags];
  if (scratch) left.push('scratch');
  const right = [];
  right.push(`${words} ${words === 1 ? 'word' : 'words'}`);
  if (mode !== 'view') right.push(`Ln ${line}, Col ${col}`);
  right.push(mode === 'view' ? scroll : scrollPercent(line, lines));
  return { left: left.join(' ▸ '), right: right.join(' ◂ ') };
}

/** Build a modeline painter bound to its host and the page's live state. */
export function createModeline({ host, getState, refresh = () => {}, onToggleMode, onSave, onScrollToggle, onSettings }) {
  const leftEl = el('span', '', { className: 'modeline-left' });
  const midSep = el('span', '  ‖  ', { className: 'modeline-sep' });
  const rightEl = el('span', '', { className: 'modeline-right' });
  // The toast: a short notice after the note's name, before the counts. Blank (and gone from the layout) unless it has something to say.
  const toastEl = el('span', '', { className: 'modeline-toast', role: 'status', hidden: true });
  toastEl.setAttribute('aria-live', 'polite');
  // A notice of what happened outside the page (an MCP client wrote a note): it glides in from the right, rests, and goes.
  // It has its own place, so a toast does not take it away; pressed, it does what it offers (opens the note).
  const noticeEl = el('span', '', { className: 'modeline-notice', role: 'status', hidden: true });
  noticeEl.setAttribute('aria-live', 'polite');
  host.replaceChildren(leftEl, midSep, toastEl, noticeEl, rightEl);
  let noticeTimer = 0;
  let noticeMs = 0;
  let onNotice = null;
  const clearNotice = () => {
    clearTimeout(noticeTimer);
    onNotice = null;
    noticeEl.classList.remove('is-leaving');
    noticeEl.replaceChildren();
    noticeEl.hidden = true;
  };
  const leaveLater = (ms) => {
    clearTimeout(noticeTimer);
    noticeTimer = setTimeout(() => {
      noticeEl.classList.add('is-leaving');
      noticeTimer = setTimeout(clearNotice, 400);
    }, ms);
  };
  /** Say `text` for `ms`, with an `icon`; `onClick` makes it a button. The pointer on it keeps it. */
  const notice = (text, { onClick = null, ms = 8000, icon: name = null } = {}) => {
    clearNotice();
    const inner = el('span', '', { className: 'modeline-notice-text' });
    if (name) inner.append(icon(name));
    inner.append(document.createTextNode(text));
    noticeEl.append(inner);
    noticeEl.title = onClick ? `${text}: open it` : text;
    onNotice = onClick;
    if (onClick) {
      noticeEl.dataset.action = 'notice';
      noticeEl.setAttribute('role', 'button');
      noticeEl.tabIndex = 0;
    } else {
      delete noticeEl.dataset.action;
      noticeEl.setAttribute('role', 'status');
      noticeEl.removeAttribute('tabindex');
    }
    noticeEl.hidden = false;
    noticeMs = ms;
    leaveLater(ms);
  };
  noticeEl.addEventListener('mouseenter', () => {
    clearTimeout(noticeTimer);
    noticeEl.classList.remove('is-leaving');
  });
  noticeEl.addEventListener('mouseleave', () => {
    if (!noticeEl.hidden) leaveLater(Math.min(noticeMs, 3000));
  });
  let toastToken = null;
  let toastTimer = 0;
  const clearToast = (token) => {
    if (token !== undefined && token !== toastToken) return; // a later message is showing; not ours to clear
    clearTimeout(toastTimer);
    toastToken = null;
    toastEl.textContent = '';
    toastEl.hidden = true;
  };
  /** Show `text` (capped at TOAST_MAX characters). Sticky ones stay until `clearToast(token)`; the others fade after `ms`. */
  const toast = (text, { sticky = false, ms = 4000, html = null } = {}) => {
    const t = String(text ?? '');
    if (!t) {
      clearToast();
      return null;
    }
    clearTimeout(toastTimer);
    const token = {};
    toastToken = token;
    if (html !== null) toastEl.innerHTML = html; // from the backend's allowlisted writer, never from user markup directly
    else toastEl.textContent = toastText(t);
    toastEl.title = t.length > TOAST_MAX || html !== null ? t : '';
    toastEl.hidden = false;
    if (!sticky) toastTimer = setTimeout(() => clearToast(token), ms);
    return token;
  };

  const act = (e) => {
    const action = e.target?.closest?.('[data-action]')?.dataset.action;
    if (action === 'toggle-mode') onToggleMode?.();
    else if (action === 'save') onSave?.();
    else if (action === 'scroll') onScrollToggle?.();
    else if (action === 'settings') onSettings?.();
    else if (action === 'notice') {
      const go = onNotice;
      clearNotice();
      go?.();
    }
    return Boolean(action);
  };
  host.addEventListener('click', act);
  host.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    if (!act(e)) return;
    e.preventDefault();
    e.stopPropagation();
  });

  // Track last rendered signature per side so scroll/cursor ticks patch text in place without DOM churn.
  const cache = { left: [], right: [] };

  const syncSegments = (parent, segments, side) => {
    const prev = cache[side];
    const sameShape =
      prev.length === segments.length &&
      prev.every((p, i) => p.kind === segments[i].kind && p.action === segments[i].action && p.title === segments[i].title && p.icon === segments[i].icon);

    if (sameShape) {
      for (let i = 0; i < segments.length; i += 1) {
        if (prev[i].text !== segments[i].text) {
          if (prev[i].textNode) prev[i].textNode.nodeValue = segments[i].text;
          else prev[i].node.textContent = segments[i].text;
          prev[i].text = segments[i].text;
        }
      }
      return;
    }

    const children = [];
    const nextCache = [];
    segments.forEach((segment, index) => {
      if (index) children.push(el('span', side === 'left' ? ' ▸ ' : ' ◂ ', { className: 'modeline-sep' }));
      const node = el('span', segment.icon ? '' : segment.text, { className: `modeline-segment modeline-${side}-${segment.kind}`, title: segment.title ?? '' });
      let textNode = null;
      // attributes, which the styles and the click go by
      if (index === 0) node.dataset.first = '';
      if (index === segments.length - 1) node.dataset.last = '';
      if (segment.action) {
        node.dataset.action = segment.action;
        node.setAttribute('role', 'button');
        node.tabIndex = 0;
      }
      if (segment.icon) {
        node.append(icon(segment.icon));
        if (segment.text) {
          textNode = document.createTextNode(segment.text);
          node.append(textNode);
        } else {
          node.setAttribute('aria-label', segment.title);
          node.setAttribute('aria-pressed', String(Boolean(segment.pressed)));
        }
      }
      children.push(node);
      nextCache.push({ kind: segment.kind, text: segment.text, action: segment.action, title: segment.title, icon: segment.icon, node, textNode });
    });
    parent.replaceChildren(...children);
    cache[side] = nextCache;
  };

  const paintModeline = function paintModeline() {
    refresh();
    const { note, mode, vimMode, wysiwyg, scratch, vaultName = '', view, stage, stageEl, viewEl, side } = getState();
    if (stage?.current) {
      host.dataset.mode = 'stage';
      const left = [
        { kind: 'mode', text: stage.current.panel ? 'CAL' : 'FILE' },
        { kind: 'title', text: stage.current.panel ? stage.current.title : stage.current.entry.name },
      ];
      const scroll = scrollLabel(stageEl.scrollTop, stageEl.scrollHeight, stageEl.clientHeight);
      const right = [{ kind: 'scroll', text: scroll, action: scroll !== 'All' ? 'scroll' : undefined, title: scroll !== 'All' ? 'Jump to top / bottom' : undefined }];
      syncSegments(leftEl, left, 'left');
      syncSegments(rightEl, right, 'right');
      return;
    }

    let info;
    if (mode === 'edit' && view) {
      const docText = view.state.doc.toString();
      const sel = view.state.selection.main;
      const line = view.state.doc.lineAt(sel.head);
      info = { mode: vimMode, line: line.number, col: sel.head - line.from + 1, lines: view.state.doc.lines, words: countWords(docText) };
    } else {
      info = { mode: 'view', words: countWords(note.content), scroll: scrollLabel(viewEl.scrollTop, viewEl.scrollHeight, viewEl.clientHeight) };
    }

    const modeKey = info.mode.startsWith('visual') ? 'visual' : info.mode;
    host.dataset.mode = modeKey;

    const title = note.title.trim() || 'Untitled Note';
    const isView = info.mode === 'view';
    const left = [
      {
        kind: 'mode',
        text: isView ? (vaultName || MODE_LABELS.view) : (MODE_LABELS[info.mode] || MODE_LABELS.normal),
        icon: isView && vaultName ? 'vault' : undefined,
        action: 'toggle-mode',
        title: mode === 'edit' ? 'Return to view mode (Esc Esc)' : 'Switch to edit mode (i)',
      },
      ...(mode === 'edit' && wysiwyg ? [{ kind: 'submode', text: 'WYSIWYG', title: 'Blocks that are done are drawn as the page (:wysiwyg to leave)' }] : []),
      { kind: 'title', text: title, title },
      ...note.tags.map((tag) => ({ kind: 'tag', text: tag })),
    ];
    if (scratch) left.push({ kind: 'scratch', text: 'scratch', action: 'save', title: 'Unsaved scratch vault — click to save' });

    const right = [];
    right.push({ kind: 'words', text: `${info.words} ${info.words === 1 ? 'word' : 'words'}` });
    if (info.mode !== 'view') right.push({ kind: 'position', text: `Ln ${info.line}, Col ${info.col}` });
    const scrollText = info.mode === 'view' ? info.scroll : scrollPercent(info.line, info.lines);
    right.push({
      kind: 'scroll',
      text: scrollText,
      action: scrollText !== 'All' ? 'scroll' : undefined,
      title: scrollText !== 'All' ? 'Jump to top / bottom' : undefined,
    });
    // the bar of a chat: `side` is 'open' or 'folded' where there is one
    if (side) right.push({ kind: 'settings', text: '', icon: 'gear-six', pressed: side === 'open', action: 'settings', title: side === 'open' ? 'Hide the settings of this chat' : 'Show the settings of this chat' });

    syncSegments(leftEl, left, 'left');
    syncSegments(rightEl, right, 'right');
  };
  paintModeline.toast = toast;
  paintModeline.clearToast = clearToast;
  paintModeline.notice = notice;
  return paintModeline;
}
