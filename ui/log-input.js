// The box under an `<event-log/>`: Enter logs what was typed. The backend draws the box (`input[data-log-note]`, the
// note it logs into); the time of the entry is not read here but by the backend, when it is made.

/** `onEntry(noteId, text)` runs when Enter is pressed in a box that has something in it. */
export function addLogInputs(target, onEntry) {
  for (const box of target.querySelectorAll('input[data-log-note]')) {
    box.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter' || e.isComposing) return;
      e.preventDefault();
      e.stopPropagation();
      const text = box.value.trim();
      if (!text) return;
      box.disabled = true; // the page is drawn again with the entry in it
      onEntry(box.dataset.logNote, text);
    });
  }
}
