// A title hierarchy projects visible summaries without changing the saved notes.
export const TITLE_DELIMITERS = ['', '/', ':', '-', '\\'];

export function projectTitles(notes, { query = '', delimiter = '', sort = 'modified', desc = true } = {}) {
  const q = query.trim().toLowerCase();
  const matching = notes.filter((n) => !q || n.title.toLowerCase().includes(q) || n.label.toLowerCase().includes(q));
  const real = new Map(notes.map((n) => [n.title, n]));
  const nodes = new Map();
  const roots = [];
  // Empty segments retain their exact prefix. Locked titles stay atomic so grouping cannot expose them.
  for (const note of matching) {
    const parts = delimiter && !note.locked ? note.title.split(delimiter) : [note.title];
    let siblings = roots;
    let prefix = '';
    for (let i = 0; i < parts.length; i++) {
      prefix = i ? prefix + delimiter + parts[i] : parts[i];
      const key = note.locked || !note.title ? `note:${note.id}` : `title:${prefix}`;
      let node = nodes.get(key);
      if (!node) {
        const saved = i === parts.length - 1 ? note : real.get(prefix);
        node = { key, title: prefix, label: parts[i] || (note.title ? '(empty segment)' : note.label), note: saved || null, children: [], modified: '', created: '' };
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
