// The box at the top of an `<interstitial-log/>`: Enter logs what was typed. The backend draws the box (`input[data-log-note]`, the
// note it logs into); the time of the entry is not read here but by the backend, when it is made.

/** `onEntry(noteId, text)` runs when Enter is pressed in a box that has something in it. */
export function addLogInputs(target, onEntry) {
  for (const cell of target.querySelectorAll('td.interstitial-now')) startClock(cell);
  for (const box of target.querySelectorAll('input[data-log-note]')) {
    box.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        box.blur();
        return;
      }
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

/**
 * The clock in the entry row: the time an entry made now will have (the hour without a zero, the minutes with one, as
 * the log shows the others), kept up to date while the page is there. Its colon blinks, so it is the one that is live.
 */
export function startClock(cell) {
  const part = (className, text) => {
    const span = document.createElement('span');
    span.className = className;
    span.textContent = text;
    return span;
  };
  const [hours, colon, minutes] = [part('clock-h', ''), part('clock-colon', ':'), part('clock-m', '')];
  cell.replaceChildren(hours, colon, minutes);
  let shown = '';
  const tick = () => {
    if (!cell.isConnected) return clearInterval(timer); // the page was drawn again
    const now = new Date();
    const text = `${now.getHours()}:${String(now.getMinutes()).padStart(2, '0')}`;
    if (text === shown) return;
    shown = text;
    hours.textContent = String(now.getHours());
    minutes.textContent = String(now.getMinutes()).padStart(2, '0');
  };
  const timer = setInterval(tick, 1000);
  tick();
}
