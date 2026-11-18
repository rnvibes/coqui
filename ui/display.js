import { showToast, trackPointer } from './toast.js';

/**
 * What a script asks the page to show (`(display :toast "...")`): the `display` topic. Each kind is shown by its own module;
 * a kind the page does not know is reported and left.
 */
const SHOWN = { toast: showToast };

export function wireDisplay(events) {
  trackPointer();
  return events.on('display', (payload) => {
    const show = SHOWN[payload.kind];
    if (!show) return console.error(`display: the page cannot show ${payload.kind}`);
    show(payload);
  });
}
