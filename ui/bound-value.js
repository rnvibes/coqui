// A bound control in the rendered page: how to read what the reader chose, as
// the text the backend stores. A checkbox is `true` or `false`; every other
// control is its own value.

/** The text to store for a control's current state. */
export function boundValue({ type, checked, value }) {
  if (type === 'checkbox') return checked ? 'true' : 'false';
  // a date and time control gives 2026-11-09T14:30; a bare time is a time today
  if (type === 'time' && value) return `T${value}`;
  return value ?? '';
}

/** What the control says it is bound to, or null when it is not a bound control. */
export function bindingOf(dataset) {
  if (!dataset || !dataset.bind || dataset.note === undefined) return null;
  return { prop: dataset.bind, noteId: dataset.note };
}

/** The note and position of a task box in the rendered page, or null when it is not one that can be ticked. */
export function taskOf(dataset) {
  if (!dataset || dataset.taskAt === undefined || !dataset.taskNote) return null;
  const at = Number(dataset.taskAt);
  return Number.isInteger(at) && at >= 0 ? { noteId: dataset.taskNote, at } : null;
}
