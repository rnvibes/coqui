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
