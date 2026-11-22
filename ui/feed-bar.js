// The bar under a feed note: a button that fetches the feed, and how the last fetch went. A feed is a note with the tag
// `feed` and a `url` field; the fetching is the backend's alone (see feed.rs), this only asks for it.

import { el, icon } from './dom.js';

/** Whether a note is one to read a feed from: it is tagged `feed` and says where the feed is. */
export function isFeed(note) {
  return !!note.tags?.includes('feed') && !!note.fields?.some((f) => f.name === 'url' && f.text.trim());
}

const fieldText = (fields, name) => (fields.find((f) => f.name === name)?.text ?? '').replace(/^"(.*)"$/s, '$1');

/** `onRefresh()` runs when the button is pressed; it returns a promise, and the button waits while it is not done. */
export function buildFeedBar(note, onRefresh) {
  const bar = el('div', '', { className: 'feed-bar' });
  const button = el('button', ' Refresh feed', { type: 'button', className: 'feed-refresh', title: 'Fetch the feed and keep what is new as notes' });
  button.prepend(icon('arrows-clockwise'));
  button.addEventListener('click', async () => {
    button.disabled = true;
    try {
      await onRefresh();
    } finally {
      button.disabled = false;
    }
  });
  const fetched = fieldText(note.fields, 'feed.fetched');
  const error = fieldText(note.fields, 'feed.error');
  const status = el('span', error ? `Last fetch failed: ${error}` : fetched ? `Fetched ${fetched}` : 'Not fetched yet', { className: error ? 'feed-status feed-error' : 'feed-status' });
  bar.append(button, status);
  return bar;
}
