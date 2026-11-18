import { el } from './dom.js';

let phosphorNames = null;
function hasPhosphorIcon(name) {
  if (!phosphorNames) {
    phosphorNames = new Set();
    for (const sheet of document.styleSheets) {
      let rules;
      try {
        rules = sheet.cssRules;
      } catch {
        continue;
      }
      for (const rule of rules || []) {
        const m = rule.selectorText?.match(/^\.ph\.ph-([a-z0-9-]+)::?before$/);
        if (m) phosphorNames.add(m[1]);
      }
    }
  }
  return phosphorNames.size === 0 || phosphorNames.has(name);
}

/**
 * Sidebar note list and tree: renders notes grouped by `sidebar_tree`, preserving
 * collapsed group state and opening notes when links are clicked.
 */
export function createSidebar({ aside, noteList, getCurrentId, call, setMessage, onOpen }) {
  let listTicket = 0;
  const collapsedGroups = new Set();

  const appendNoteIcon = (target, n, fallback) => {
    if (n.icon?.startsWith('icon:')) {
      const name = n.icon.slice(5);
      target.append(hasPhosphorIcon(name) ? el('i', '', { className: `ph ph-${name}` }) : fallback());
    } else if (n.icon) {
      const img = el('img', '', {
        className: 'note-icon',
        src: `media://localhost/note/${encodeURIComponent(n.icon)}`,
        alt: '',
        loading: 'lazy',
      });
      img.addEventListener('error', () => img.replaceWith(fallback()), { once: true });
      target.append(img);
    } else {
      target.append(fallback());
    }
  };

  const renderNoteItem = (n) => {
    const item = el('li');
    appendNoteIcon(item, n, () => el('i', '', { className: `ph ph-${n.media ? 'image' : 'note'}` }));
    item.append(' ');
    if (n.id === getCurrentId()) {
      item.append(el('strong', n.label));
    } else {
      const link = el('a', n.label, { href: '#' });
      link.dataset.id = n.id;
      item.append(link);
    }
    return item;
  };

  async function refresh() {
    const ticket = ++listTicket;
    let notes;
    try {
      notes = await call('list_notes');
    } catch (e) {
      setMessage(String(e)); // with no vault open `call` has already taken over the window
      return;
    }
    if (ticket !== listTicket) return; // a newer refresh has started; this answer is old
    let tree;
    try {
      tree = await call('sidebar_tree');
    } catch (e) {
      setMessage(String(e));
      tree = [{ kind: 'all' }];
    }
    if (ticket !== listTicket) return;

    const poolById = new Map(notes.map((n) => [n.id, n]));
    const mediaByTitle = new Map(notes.filter((n) => n.media && n.title).map((n) => [n.title, n.id]));
    const resolveGroupIcon = (raw) => {
      if (!raw) return null;
      if (raw.startsWith('icon:')) return raw;
      if (mediaByTitle.has(raw)) return mediaByTitle.get(raw);
      return hasPhosphorIcon(raw) ? `icon:${raw}` : null;
    };
    // A note is listed in every group whose query picks it up. `placed` is only what the All group is left with.
    const placed = new Set();
    const resolveNode = (node) => {
      if (node.kind === 'all') return { kind: 'all' };
      if (node.kind === 'flat') {
        const items = (node.note_ids || []).map((id) => poolById.get(id)).filter(Boolean);
        for (const n of items) placed.add(n.id);
        return { kind: 'flat', items };
      }
      const children = (node.children || []).map(resolveNode);
      const items = [];
      for (const id of node.note_ids || []) {
        const match = poolById.get(id);
        if (match) {
          placed.add(id);
          items.push(match);
        }
      }
      const empty = items.length === 0 && children.every((c) => c.kind === 'group' && c.empty);
      return { kind: 'group', name: node.name, icon: resolveGroupIcon(node.icon), items, children, empty };
    };
    const resolved = (Array.isArray(tree) && tree.length ? tree : [{ kind: 'all' }]).map(resolveNode);
    const remaining = notes.filter((n) => !placed.has(n.id));

    const renderGroupItem = (g, path) => {
      const key = `${path}/${g.name}`;
      const details = el('details', '', { className: g.empty ? 'sidebar-group sidebar-group-empty' : 'sidebar-group' });
      details.open = !collapsedGroups.has(key);
      details.addEventListener('toggle', () => {
        if (details.open) collapsedGroups.delete(key);
        else collapsedGroups.add(key);
      });
      const summary = el('summary');
      appendNoteIcon(summary, { icon: g.icon }, () => document.createTextNode('@'));
      summary.append(g.icon ? ` ${g.name}` : g.name);
      const list = el('ul');
      list.append(...g.items.map(renderNoteItem), ...g.children.map((c) => renderNode(c, key)).flat());
      details.append(summary, list);
      const groupItem = el('li', '', { className: 'sidebar-group-item' });
      groupItem.append(details);
      return groupItem;
    };
    const renderNode = (node, path = '') => {
      if (node.kind === 'all') return remaining.map(renderNoteItem);
      if (node.kind === 'flat') return node.items.map(renderNoteItem);
      return [renderGroupItem(node, path)];
    };

    // notes listed on their own come first, above the notes no group took and above every group
    const ordered = [...resolved.filter((n) => n.kind === 'flat'), ...resolved.filter((n) => n.kind !== 'flat')];
    noteList.replaceChildren(...ordered.flatMap((n) => renderNode(n)));
  }

  aside.addEventListener('click', (e) => {
    const a = e.target.closest && e.target.closest('a[data-id]');
    if (!a) return;
    e.preventDefault();
    onOpen(a.dataset.id);
  });

  return { refresh };
}
