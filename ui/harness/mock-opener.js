// Links to the web: remembered, not opened.
export async function openUrl(url) {
  (window.__opened ||= []).push(url);
}
