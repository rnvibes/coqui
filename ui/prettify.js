// Prettify symbols: the text comes back from the backend with `lambda` as `λ`
// (or the other way); the editor applies it as one small change, so the cursor
// and the undo history stay where they were.

/** The smallest single replacement that turns `before` into `after`, or null when they are the same. */
export function minimalChange(before, after) {
  if (before === after) return null;
  let start = 0;
  const shortest = Math.min(before.length, after.length);
  while (start < shortest && before[start] === after[start]) start++;
  let endBefore = before.length;
  let endAfter = after.length;
  while (endBefore > start && endAfter > start && before[endBefore - 1] === after[endAfter - 1]) {
    endBefore--;
    endAfter--;
  }
  return { from: start, to: endBefore, insert: after.slice(start, endAfter) };
}

/**
 * The changes that turn `before` into `after`, one for each line that differs, so a cursor on a line that did not
 * change does not move, and one on a line that did stays near where it was. Both texts must have the same lines
 * (the formatter changes what a line says, never how many there are); when they do not, it is one change for all.
 * The positions are in `before`, as CodeMirror takes them.
 */
export function lineChanges(before, after) {
  if (before === after) return [];
  const a = before.split('\n');
  const b = after.split('\n');
  if (a.length !== b.length) return [minimalChange(before, after)];
  const changes = [];
  let at = 0;
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) {
      const c = minimalChange(a[i], b[i]);
      changes.push({ from: at + c.from, to: at + c.to, insert: c.insert });
    }
    at += a[i].length + 1;
  }
  return changes;
}
