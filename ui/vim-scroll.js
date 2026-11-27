/**
 * Vim's keys for scrolling what is read (a note, or a file on the stage): j k h l, d u, Ctrl-D Ctrl-U Ctrl-F Ctrl-B, G, and
 * g g. Gives a function of the key and what to scroll, which says whether it took the key.
 */
export function createVimScroll() {
  let lastGAt = 0;
  function handleVimScroll(e, target) {
    if (e.metaKey || e.altKey) return false;
    if (e.ctrlKey) {
      const k = e.key.toLowerCase();
      if (k === 'd' || k === 'u' || k === 'f' || k === 'b') {
        e.preventDefault();
        const factor = k === 'd' || k === 'u' ? 0.5 : 0.9;
        const dir = k === 'd' || k === 'f' ? 1 : -1;
        target.scrollTop += dir * Math.max(60, Math.round(target.clientHeight * factor));
        lastGAt = 0;
        return true;
      }
      return false;
    }
    if (e.key === 'j') {
      e.preventDefault();
      target.scrollTop += 60;
    } else if (e.key === 'k') {
      e.preventDefault();
      target.scrollTop -= 60;
    } else if (e.key === 'h') {
      e.preventDefault();
      target.scrollLeft -= 60;
    } else if (e.key === 'l') {
      e.preventDefault();
      target.scrollLeft += 60;
    } else if (e.key === 'd') {
      e.preventDefault();
      target.scrollTop += Math.max(60, Math.round(target.clientHeight * 0.5));
    } else if (e.key === 'u') {
      e.preventDefault();
      target.scrollTop -= Math.max(60, Math.round(target.clientHeight * 0.5));
    } else if (e.key === 'G') {
      e.preventDefault();
      target.scrollTop = target.scrollHeight;
    } else if (e.key === 'g') {
      const now = Date.now();
      if (now - lastGAt <= 400) {
        e.preventDefault();
        target.scrollTop = 0;
        lastGAt = 0;
      } else {
        lastGAt = now;
      }
      return true;
    } else {
      lastGAt = 0;
      return false;
    }
    lastGAt = 0;
    return true;
  }
  return handleVimScroll;
}
