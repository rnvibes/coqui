import { el } from './dom.js';

/**
 * The tags row of a note form: each tag with a × to remove it, and a box to add one (Enter or comma).
 * `getTags` returns the array being edited, so the note can swap its array whenever it likes;
 * `onChange` runs after an add or a remove. Call `paint()` when the array has changed from outside.
 */
export function tagsEditor(getTags, onChange = () => {}, { label = true } = {}) {
  const root = el('div');
  const input = el('input', '', { type: 'text', placeholder: 'Press enter to confirm tag…', autocomplete: 'off' });

  function paint() {
    root.replaceChildren(...(label ? ['Tags: '] : []));
    for (const tag of getTags()) {
      const remove = el('button', '×', { type: 'button', title: `Remove ${tag}` });
      remove.addEventListener('click', () => {
        const tags = getTags();
        tags.splice(tags.indexOf(tag), 1);
        paint();
        onChange();
      });
      root.append(el('span', tag), remove, ' ');
    }
    root.append(input);
  }

  /** Take what is typed in the box as a tag. Whether there was anything to take. */
  function commit() {
    const tag = input.value.trim();
    input.value = '';
    if (!tag) return false;
    const tags = getTags();
    if (!tags.includes(tag)) tags.push(tag);
    paint();
    onChange();
    return true;
  }

  input.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' && e.key !== ',') return;
    e.preventDefault();
    commit();
    input.focus();
  });

  // `commit` is for a form that is saved with a tag typed and not yet confirmed: it is a tag, not something to lose
  return { el: root, paint, commit };
}
