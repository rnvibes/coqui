// A chat note keeps what the model thought before it answered as `<thought>...</thought>` blocks, each above its answer.
// `Remove Thought Blocks` (Edit menu) takes them out of the note, with the blank line that follows each, so the
// question and the answer are left as they were.

/** The text with its thought blocks taken out, and how many there were. */
export function removeThoughtBlocks(text) {
  let removed = 0;
  const out = text.replace(/<thought>[\s\S]*?<\/thought>[ \t]*\n*/g, () => {
    removed += 1;
    return '';
  });
  return { text: removed ? out : text, removed };
}
