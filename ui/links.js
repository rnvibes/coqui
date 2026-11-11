// Links to the web. A click on one opens the address in the default browser: left
// alone, the web view would navigate the whole window away from the app. Only web
// and mail addresses are opened; any other link in a page does nothing.

/** The address to open for a link's `href`, or null when it is not a web or mail address. */
export function externalUrl(href) {
  if (typeof href !== 'string') return null;
  const h = href.trim();
  return /^(https?:\/\/|mailto:)/i.test(h) ? h : null;
}
