// A bound control in the rendered page: what it says it is bound to. What the reader
// chose goes to the backend as the control's own state; the backend decides how it is stored.

/** What the control says it is bound to, or null when it is not a bound control. */
export function bindingOf(dataset) {
  if (!dataset || !dataset.bind || dataset.note === undefined) return null;
  return { prop: dataset.bind, noteId: dataset.note };
}

/** The note and position of a task box in the rendered page (and the field it is in, when it is in one), or null when it is not one that can be ticked. */
export function taskOf(dataset) {
  if (!dataset || dataset.taskAt === undefined || !dataset.taskNote) return null;
  const at = Number(dataset.taskAt);
  if (!Number.isInteger(at) || at < 0) return null;
  // a box in an entry of an interstitial log is in a field of the note, not in its text
  return dataset.taskField ? { noteId: dataset.taskNote, at, field: dataset.taskField } : { noteId: dataset.taskNote, at };
}
