// A note started by clicking a link to a note that does not exist yet. It is a
// promise: the title is filled in, but nothing is saved until the note has
// something in it, so backing out leaves no empty note behind.

/** The title of the note that is on screen when no note is open: the scratch note, which is never kept in the vault.
 *  Giving it another title and saving makes a real note. */
export const SCRATCH_TITLE = '@:/tmp/repl';
/** Its id: the same in every vault, and not an id a note in a vault can have. */
export const TMP_ID = 'tmp-repl';

/** True when the note has nothing worth a row. A title that is only the promised one does not count. */
export function isBlankDraft(note, promise) {
  const titled = note.title.trim() !== '' && note.title !== promise && note.title !== SCRATCH_TITLE;
  return !titled && !note.content.trim() && note.tags.length === 0 && note.fields.length === 0;
}
