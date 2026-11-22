// The status line: status data, DOM rendering, and visual segments live here.
import { el } from './dom.js';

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

/** The two halves of the line as text. `mode` is 'view' or a Vim mode. */
export function modelineText({ mode = 'view', title = '', tags = [], scratch = false, words = 0, line = 1, col = 1, lines = 1, scroll = 'All', chatTokens = null }) {
  const left = [MODE_LABELS[mode] || MODE_LABELS.normal, title.trim() || 'Untitled Note', ...tags];
  if (scratch) left.push('scratch');
  const right = [];
  if (chatTokens) {
    right.push(`note(${formatTokens(chatTokens.note)} tok) think(${formatTokens(chatTokens.think)} tok)`);
  }
  right.push(`${words} ${words === 1 ? 'word' : 'words'}`);
  if (mode !== 'view') right.push(`Ln ${line}, Col ${col}`);
  right.push(mode === 'view' ? scroll : scrollPercent(line, lines));
  return { left: left.join(' ▸ '), right: right.join(' ◂ ') };
}

/** Build a modeline painter bound to its host and the page's live state. */
export function createModeline({ host, getState, refresh = () => {} }) {
  const renderSegments = (parent, segments, side) => {
    const children = [];
    segments.forEach((segment, index) => {
      if (index) children.push(el('span', side === 'left' ? ' ▸ ' : ' ◂ ', { className: 'modeline-sep' }));
      children.push(el('span', segment.text, {
        className: `modeline-segment modeline-${side}-${segment.kind}`,
        ...(index === 0 ? { 'data-first': '' } : {}),
        ...(index === segments.length - 1 ? { 'data-last': '' } : {}),
      }));
    });
    parent.replaceChildren(...children);
  };

  return function paintModeline() {
    refresh();
    const { note, mode, vimMode, scratch, view, stage, stageEl, viewEl } = getState();
    if (stage?.current) {
      const left = [{ kind: 'mode', text: stage.current.panel ? 'CAL' : 'FILE' }, { kind: 'title', text: stage.current.panel ? stage.current.title : stage.current.entry.name }];
      const right = [{ kind: 'scroll', text: scrollLabel(stageEl.scrollTop, stageEl.scrollHeight, stageEl.clientHeight) }];
      host.replaceChildren();
      const leftEl = el('span', '', { className: 'modeline-left' });
      const rightEl = el('span', '', { className: 'modeline-right' });
      renderSegments(leftEl, left, 'left');
      renderSegments(rightEl, right, 'right');
      host.append(leftEl, el('span', '  ‖  ', { className: 'modeline-sep' }), rightEl);
      return;
    }

    let info;
    let docText = note.content;
    if (mode === 'edit' && view) {
      docText = view.state.doc.toString();
      const sel = view.state.selection.main;
      const line = view.state.doc.lineAt(sel.head);
      info = { mode: vimMode, line: line.number, col: sel.head - line.from + 1, lines: view.state.doc.lines, words: countWords(docText) };
    } else {
      info = { mode: 'view', words: countWords(note.content), scroll: scrollLabel(viewEl.scrollTop, viewEl.scrollHeight, viewEl.clientHeight) };
    }

    const title = note.title.trim() || 'Untitled Note';
    const left = [
      { kind: 'mode', text: MODE_LABELS[info.mode] || MODE_LABELS.normal },
      { kind: 'title', text: title },
      ...note.tags.map((tag) => ({ kind: 'tag', text: tag })),
      ...(scratch ? [{ kind: 'scratch', text: 'scratch' }] : []),
    ];
    const right = [];
    if (note.content_type === 'vnd.note-chat') {
      const tokens = chatTokenStats(docText);
      right.push({ kind: 'tokens', text: `note(${formatTokens(tokens.note)} tok) think(${formatTokens(tokens.think)} tok)` });
    }
    right.push({ kind: 'words', text: `${info.words} ${info.words === 1 ? 'word' : 'words'}` });
    if (info.mode !== 'view') right.push({ kind: 'position', text: `Ln ${info.line}, Col ${info.col}` });
    right.push({ kind: 'scroll', text: info.mode === 'view' ? info.scroll : scrollPercent(info.line, info.lines) });

    host.replaceChildren();
    const leftEl = el('span', '', { className: 'modeline-left' });
    const rightEl = el('span', '', { className: 'modeline-right' });
    renderSegments(leftEl, left, 'left');
    renderSegments(rightEl, right, 'right');
    host.append(leftEl, el('span', '  ‖  ', { className: 'modeline-sep' }), rightEl);
  };
}
