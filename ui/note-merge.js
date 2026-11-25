// What the page has of a note against what the vault had when it was read: whether there is anything to save, and how to
// put a save together with a change made elsewhere (an MCP client, a feed, a chat) in between.

/** The saved parts of a note, put so that two of the same note compare equal. */
export function parts(n) {
  return {
    title: (n.title ?? '').trim(),
    // the editor holds every line end as \n
    content: (n.content ?? '').replace(/\r\n?/g, '\n'),
    content_type: n.content_type,
    tags: [...new Set((n.tags ?? []).map((t) => t.trim()).filter(Boolean))].sort(),
    fields: [...new Map((n.fields ?? []).filter((f) => f.name.trim()).map((f) => [f.name.trim(), f.text ?? '']))].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)),
  };
}

export const sameNote = (a, b) => JSON.stringify(parts(a)) === JSON.stringify(parts(b));

/**
 * `mine` and `theirs`, both made from `base`, as one note: each part, field and tag is taken from whichever changed it.
 * `conflicts` names those both changed, differently; the note has mine for them.
 */
export function mergeNotes(base, mine, theirs) {
  const [b, m, t] = [parts(base), parts(mine), parts(theirs)];
  const conflicts = [];
  const pick = (name, was, ours, other) => {
    if (ours === other || other === was) return ours;
    if (ours === was) return other;
    conflicts.push(name);
    return ours;
  };
  const note = {};
  for (const name of ['title', 'content', 'content_type']) note[name] = pick(name, b[name], m[name], t[name]);
  const has = (list, tag) => list.includes(tag);
  note.tags = [...new Set([...m.tags, ...t.tags])].filter((tag) => pick(tag, has(b.tags, tag), has(m.tags, tag), has(t.tags, tag)));
  const [bf, mf, tf] = [b, m, t].map((n) => new Map(n.fields));
  note.fields = [];
  for (const name of new Set([...mf.keys(), ...tf.keys()])) {
    const text = pick(`field ${name}`, bf.get(name), mf.get(name), tf.get(name));
    if (text !== undefined) note.fields.push({ name, text });
  }
  return { note, conflicts };
}
