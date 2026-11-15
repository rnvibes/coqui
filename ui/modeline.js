// The status line: the Vim mode, the note's title and tags on the left; words,
// line and column, and how far down you are on the right. This file only
// decides what to show.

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
