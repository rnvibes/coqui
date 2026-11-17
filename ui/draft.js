// A note started by clicking a link to a note that does not exist yet. It is a
// promise: the title is filled in, but nothing is saved until the note has
// something in it, so backing out leaves no empty note behind.

/** True when the note has nothing worth a row. A title that is only the promised one does not count. */
export function isBlankDraft(note, promise) {
  const titled = note.title.trim() !== '' && note.title !== promise;
  return !titled && !note.content.trim() && note.tags.length === 0 && note.fields.length === 0;
}
