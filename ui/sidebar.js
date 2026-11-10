// The sidebar: one list of every note. Each is a link that opens it, except the
// one on show, which is only named.

/** What to call a note in the list. A note with no title still needs something to click. */
export function noteLabel(note) {
  const title = (note.title || '').trim();
  return title || `Untitled (${note.id.slice(0, 8)})`;
}
