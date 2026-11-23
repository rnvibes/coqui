import { showToast, trackPointer } from './toast.js';

/**
 * What a script asks the page to show (`(display :toast "...")`): the `display` topic. Each kind is shown by its own module;
 * a kind the page does not know is reported and left.
 */
const SHOWN = {
  toast: showToast,
  // `(modeline-toast "text" :duration 2.5)`: the modeline's toast; the text read as inline markup, `seconds` 0 until the next
  'modeline-toast': (p) => modelineToast?.(p.text, { html: p.html, ...(p.seconds === undefined ? {} : p.seconds === 0 ? { sticky: true } : { ms: p.seconds * 1000 }) }),
};

export function wireDisplay(events, { modelineToast } = {}) {
  trackPointer();
  return events.on('display', (payload) => {
    const show = SHOWN[payload.kind];
    if (!show) return console.error(`display: the page cannot show ${payload.kind}`);
    show(payload);
  });
}
