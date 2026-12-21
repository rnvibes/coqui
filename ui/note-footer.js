// The footer of a note: what is known of it besides its text. Title, kind, when it was made and last saved, its tags,
// and the notes it links to and is linked from, as a card under the page. Read only: the editor is where they change.
// Tags and notes are things to click, and the rest says what it is in its tooltip.
import { el, icon } from './dom.js';
import { contentTypes, conversionsOf } from './content-types.js';
import { openContextMenu } from './context-menu.js';

const pad = (n) => String(n).padStart(2, '0');

/** `2026-12-06 14:03`, in the reader's time. */
function stamp(text) {
  const d = new Date(text);
  if (Number.isNaN(d.getTime())) return text;
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** `3 days ago`, for a tooltip. */
function ago(text) {
  const seconds = Math.round((Date.now() - new Date(text).getTime()) / 1000);
  if (!Number.isFinite(seconds)) return '';
  if (seconds < 60) return 'just now';
  for (const [unit, size] of [['minute', 60], ['hour', 3600], ['day', 86400], ['month', 2592000], ['year', 31536000]].reverse()) {
    if (seconds >= size) {
      const n = Math.floor(seconds / size);
      return `${n} ${unit}${n === 1 ? '' : 's'} ago`;
    }
  }
  return '';
}

/**
 * `onTag(tag)` shows a tag in the Index; `onConvert(type)` converts the note to `type`, which its type chip offers when it can. A note is linked as the page links one (`a[data-target]`), so the page's own click
 * handler opens it, or starts it when no note has that title yet.
 */
export function createNoteFooter({ onTag, onConvert }) {
  const card = el('section', '', { className: 'note-meta', ariaLabel: 'About this note' });
  card.hidden = true;

  const row = (name, tip, ...content) => {
    const label = el('span', name, { className: 'note-meta-label' });
    const value = el('div', '', { className: 'note-meta-value' });
    value.append(...content);
    label.title = tip;
    card.append(label, value);
    return value;
  };
  const chip = (text, tip, iconName) => {
    const c = el('span', '', { className: 'note-meta-chip', title: tip });
    if (iconName) c.append(icon(iconName), ' ');
    c.append(text);
    return c;
  };
  const noteLinks = (links) =>
    links.map((l) => {
      const a = el('a', l.title || '(untitled)', { className: l.id ? 'note-meta-link' : 'note-meta-link missing', href: '#', title: l.id ? `Open ${l.title}` : `No note is titled ${l.title} yet: start it` });
      a.dataset.target = l.title;
      return a;
    });

  return {
    el: card,
    hide() {
      card.hidden = true;
      card.replaceChildren();
    },
    /** Draw the footer for `note`, with what the backend says of it (`meta`: null for one not saved yet). */
    show(note, meta) {
      card.replaceChildren();
      const kind = contentTypes().find(([mime]) => mime === note.content_type)?.[1] ?? note.content_type;
      row('title', 'The title of the note', chip(note.title.trim() || 'Untitled', 'The note’s title', 'text-aa'));
      const to = onConvert && !note.lock ? conversionsOf(note.content_type) : [];
      const typeChip = chip(kind, note.content_type, 'file-code');
      if (to.length) {
        const b = el('button', '', { type: 'button', className: 'note-meta-chip note-meta-tag', title: `${note.content_type}\nClick to convert it` });
        b.append(icon('file-code'), ` ${kind} `, icon('caret-down'));
        b.addEventListener('click', () => {
          const at = b.getBoundingClientRect();
          openContextMenu(at.left, at.bottom + 4, to.map(([mime, label]) => ({ label: `Convert to ${label}`, icon: 'arrows-left-right', act: () => onConvert(mime) })));
        });
        row('type', `Written as ${note.content_type}`, b);
      } else row('type', `Written as ${note.content_type}`, typeChip);
      if (meta) {
        row('created', ago(meta.created), chip(stamp(meta.created), `Created ${ago(meta.created)}\n${meta.created}`, 'calendar-plus'));
        row('modified', ago(meta.modified), chip(stamp(meta.modified), `Saved ${ago(meta.modified)}\n${meta.modified}`, 'pencil-simple-line'));
      }
      const tags = note.tags.map((t) => {
        const b = el('button', '', { type: 'button', className: 'note-meta-chip note-meta-tag', title: `Show ${t} in the Index` });
        b.append(icon('hash'), ` ${t}`);
        b.addEventListener('click', () => onTag?.(t));
        return b;
      });
      row('tags', 'Tags: click one to see what else has it', ...(tags.length ? tags : [el('span', 'none', { className: 'note-meta-none' })]));
      if (meta) {
        row('backlinks', 'Notes that link here', ...(meta.backlinks.length ? noteLinks(meta.backlinks) : [el('span', 'none', { className: 'note-meta-none' })]));
        if (meta.links.length) row('links', 'Notes this one links to', ...noteLinks(meta.links));
      }
      card.hidden = false;
    },
  };
}
