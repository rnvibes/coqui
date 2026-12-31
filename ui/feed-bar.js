// The bar under a feed note: a button that fetches the feed, and how the last fetch went. A feed is a note with the tag
// `feed` and a `url` field; the fetching is the backend's alone (see feed.rs), this only asks for it.

import { el, icon } from './dom.js';

/** Whether a note is one to read a feed from: it is tagged `feed` and says where the feed is. */
export function isFeed(note) {
  return !!note.tags?.includes('feed') && !!note.fields?.some((f) => f.name === 'url' && f.text.trim());
}

const fieldText = (fields, name) => (fields.find((f) => f.name === name)?.text ?? '').replace(/^"(.*)"$/s, '$1');

/** `onRefresh()` runs when the button is pressed; it returns a promise, and the button waits while it is not done.
 *  `news` puts the feed in News or takes it out (news.rs): `state()` and `set(on)` each give `{ on, error }`, or null. */
export function buildFeedBar(note, onRefresh, news) {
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
  const show = el('button', 'Show in News', { type: 'button', className: 'feed-news' });
  show.style.visibility = 'hidden'; // its room is kept until it is known which way it is
  const problem = el('span', '', { className: 'feed-status feed-error' });
  const paint = (s) => {
    if (!s) return;
    show.style.visibility = '';
    show.setAttribute('aria-pressed', String(s.on));
    show.title = s.on ? 'Take this feed out of News' : 'List this feed’s headlines in News, and fetch them when it is opened';
    problem.textContent = s.error ? `News could not fetch it: ${s.error}` : '';
  };
  show.addEventListener('click', async () => {
    show.disabled = true;
    paint(await news.set(show.getAttribute('aria-pressed') !== 'true'));
    show.disabled = false;
  });
  void news.state().then(paint);
  bar.append(button, show, status, problem);
  return bar;
}
