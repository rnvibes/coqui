// Where the window has been: the notes behind the one on show and those ahead of it, as a browser keeps its pages.
// A place is `{ id, top }`, or `{ day, top }` for a day of the journal with no note yet; `top` is how far down it was
// read. A page that is neither (a new note not saved) is no place, `null`, and is not gone back to.

const keyOf = (place) => (place ? (place.day ? `day:${place.day}` : `id:${place.id}`) : null);

export function createNoteHistory() {
  const stacks = { back: [], forward: [] };
  const other = { back: 'forward', forward: 'back' };
  /** The nearest place in `dir` that is not the one on show, or null. */
  const next = (dir, here) => stacks[dir].findLast((p) => keyOf(p) !== keyOf(here)) ?? null;
  return {
    next,
    /** Another note was opened: `from` is behind it, and what was ahead is let go. */
    visit(from, to) {
      stacks.forward = [];
      if (from && keyOf(from) !== keyOf(to)) stacks.back.push(from);
      // out of a page that is no place, to where it was opened from: that is on show, not behind
      else if (!from && to && keyOf(stacks.back.at(-1)) === keyOf(to)) stacks.back.pop();
    },
    /** Went to `place`, which `next(dir)` gave: `from` is now the other way. */
    travel(dir, place, from) {
      stacks[dir].length = stacks[dir].lastIndexOf(place);
      if (from) stacks[other[dir]].push(from);
    },
    /** A note that is gone is no place any more. */
    forget(id) {
      for (const dir of ['back', 'forward']) stacks[dir] = stacks[dir].filter((p) => p.id !== id);
    },
  };
}
