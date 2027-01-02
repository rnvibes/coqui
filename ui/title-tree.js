// A title hierarchy projects visible summaries without changing the saved notes.
export const TITLE_DELIMITERS = ['', '/', ':', '-', '\\'];
export const DEFAULT_TITLE_DELIMITER = '/';

/**
 * The delimiter the sidebar was left with. The flat list (`''`) is kept only when it was picked (`notesFlat`): the state
 * is saved whole, so one from when flat was the default says `''` whether or not anybody chose it.
 */
export function keptDelimiter({ notesDelimiter, notesFlat } = {}) {
  if (notesDelimiter && TITLE_DELIMITERS.includes(notesDelimiter)) return notesDelimiter;
  return notesFlat === true ? '' : DEFAULT_TITLE_DELIMITER;
}

export function projectTitles(notes, { query = '', delimiter = '', sort = 'modified', desc = true } = {}) {
  const q = query.trim().toLowerCase();
  const matching = notes.filter((n) => !q || n.title.toLowerCase().includes(q) || n.label.toLowerCase().includes(q));
  // Whitespace around a delimiter is spacing, not part of a group's name: `Coqui source - a` belongs to `Coqui source`,
  // and `Earth 2736 / Nazghul` is the node `Earth 2736/Nazghul` that `Earth 2736 / Nazghul / Ranks` sits under. A title
  // with no delimiter in it is its own path, exactly.
  const segments = (title) => {
    const raw = delimiter ? title.split(delimiter) : [title];
    return raw.length > 1 ? raw.map((p) => p.trim()) : raw;
  };
  // the saved note at each path, an exact title first when two titles differ only in spacing (`A/B`, `A / B`)
  const real = new Map();
  for (const n of notes) {
    const path = segments(n.title).join(delimiter);
    if (!real.has(path) || n.title === path) real.set(path, n);
  }
  const nodes = new Map();
  const roots = [];
  // Empty segments retain their exact prefix. Locked titles stay atomic so grouping cannot expose them.
  for (const note of matching) {
    const parts = note.locked ? [note.title] : segments(note.title);
    let siblings = roots;
    let prefix = '';
    for (let i = 0; i < parts.length; i++) {
      prefix = i ? prefix + delimiter + parts[i] : parts[i];
      const last = i === parts.length - 1;
      let key = note.locked || !note.title ? `note:${note.id}` : `title:${prefix}`;
      // the other of two titles that differ only in spacing is a node of its own, not hidden behind the first
      if (last && real.get(prefix) !== note) key = `note:${note.id}`;
      let node = nodes.get(key);
      if (!node) {
        const saved = last ? note : real.get(prefix);
        node = { key, title: saved?.title ?? prefix, label: parts[i] || (note.title ? '(empty segment)' : note.label), note: saved || null, children: [], modified: '', created: '' };
        nodes.set(key, node);
        siblings.push(node);
      }
      if (note.modified > node.modified) node.modified = note.modified;
      if (note.created > node.created) node.created = note.created;
      siblings = node.children;
    }
  }
  const compare = (a, b) => a < b ? -1 : a > b ? 1 : 0;
  function order(list) {
    for (const n of list) {
      if (n.note) {
        n.modified = n.note.modified || '';
        n.created = n.note.created || '';
      }
      order(n.children);
    }
    list.sort((a, b) => {
      const av = sort === 'title' ? a.title.toLowerCase() : a[sort] || '';
      const bv = sort === 'title' ? b.title.toLowerCase() : b[sort] || '';
      return compare(av, bv) * (desc ? -1 : 1) || compare(a.title, b.title) || compare(a.key, b.key);
    });
  }
  order(roots);
  return { roots, nodes };
}
