// The headlines, listed under a note that has the field `coqui:headlines` (see news.rs). Each is a line: its title, which
// opens in the browser, then where and when, and Keep, a bookmark in the margin seen when the line is pointed at or reached with Tab. A headline
// that is kept is a note, and its title opens that instead.

import { el, icon } from './dom.js';

export const isNews = (note) => !!note.fields?.some((f) => f.name === 'coqui:headlines');

/** When a headline was published, as briefly as it can be said: the time today, else the day, with a year not this one. */
export function newsTime(published, now = new Date()) {
  const at = published ? new Date(published.replace(' UTC', 'Z').replace(' ', 'T')) : null;
  if (!at || Number.isNaN(at.getTime())) return '';
  if (at.toDateString() === now.toDateString()) return at.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  return at.toLocaleDateString([], { day: 'numeric', month: 'short', ...(at.getFullYear() === now.getFullYear() ? {} : { year: 'numeric' }) });
}

/** The list. `onKeep(id)` keeps a headline and gives whether it did; `onOpen(id)` opens the note one was kept as. */
export function buildHeadlines(headlines, { onKeep, onOpen }) {
  const box = el('section', '', { className: 'headlines' });
  box.setAttribute('aria-label', 'Headlines');
  if (!headlines.length) {
    box.append(el('p', 'No headlines yet. Open a feed’s note and press Show in News.', { className: 'headlines-empty' }));
    return box;
  }
  const list = el('ul');
  for (const h of headlines) {
    const row = el('li');
    // what a feed says is put in as text, never as HTML; the backend has checked that a link is a web address
    const title = el('a', h.title, { className: 'headline' });
    if (h.link) title.setAttribute('href', h.link);
    const kept = () => {
      row.classList.add('kept');
      title.setAttribute('href', '#');
      title.title = 'Kept: open the note';
      title.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        onOpen(h.id);
      });
    };
    row.append(title, el('span', [h.source, newsTime(h.published)].filter(Boolean).join(' · '), { className: 'headline-from' }));
    if (h.kept) kept();
    else {
      const keep = el('button', '', { type: 'button', className: 'headline-keep', title: 'Keep as a note' });
      keep.append(icon('bookmark-simple'));
      keep.setAttribute('aria-label', `Keep “${h.title}”`);
      keep.addEventListener('click', async () => {
        const focused = document.activeElement === keep;
        keep.disabled = true;
        if (!(await onKeep(h.id))) return void (keep.disabled = false);
        keep.remove();
        kept();
        if (focused) title.focus();
      });
      row.append(keep);
    }
    list.append(row);
  }
  box.append(list);
  return box;
}
