// The bar under a model's note: how the model is, and a button that loads it or lets it go. A model's note is one with a
// `model-file` that a chat could run: not a projector, nor a model that only embeds.

import { el, icon } from './dom.js';

const field = (note, name) => (note.fields?.find((f) => f.name === name)?.text ?? '').trim().replace(/^"(.*)"$/s, '$1');

export function isModel(note) {
  if (!field(note, 'model-file')) return false;
  const can = field(note, 'capabilities').split(/[\s,]+/);
  return can.includes('chat') || !(can.includes('embed') || can.includes('projector'));
}

const SAID = { unloaded: 'Not loaded', loading: 'Loading…', loaded: 'Loaded', busy: 'Loaded, answering' };

/** `onAct('load' | 'unload')` runs when the button is pressed; the button waits while its promise is not done. */
export function buildModelBar(status, onAct) {
  const bar = el('div', '', { className: 'feed-bar model-bar' });
  const act = status === 'loaded' || status === 'busy' ? 'unload' : 'load';
  const button = el('button', act === 'load' ? ' Load model' : ' Unload model', { type: 'button', className: 'model-act' });
  button.title = act === 'load' ? 'Load the model into memory' : 'Let the model go from memory, once it has finished answering';
  button.prepend(icon(act === 'load' ? 'play' : 'eject'));
  button.disabled = status === 'loading';
  button.addEventListener('click', async () => {
    button.disabled = true;
    try {
      await onAct(act);
    } finally {
      button.disabled = false;
    }
  });
  const failed = status.startsWith('failed');
  bar.append(button, el('span', SAID[status] ?? status, { className: failed ? 'feed-status feed-error' : 'feed-status' }));
  return bar;
}
