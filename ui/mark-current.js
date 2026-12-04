// The note being read is marked in the lists that show it (a list item of class `current`).

/** Mark the note `id` in every list in `root` that shows it, and unmark the rest. Gives the items marked. */
export function markCurrent(root, id) {
  for (const li of root.querySelectorAll('li.current')) li.classList.remove('current');
  const marked = [];
  if (!id) return marked;
  for (const a of root.querySelectorAll('a[data-id]')) {
    const li = a.dataset.id === id ? a.closest('li') : null;
    if (li) {
      li.classList.add('current');
      marked.push(li);
    }
  }
  return marked;
}
