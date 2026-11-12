// Media on disk: the backend writes `<img>`, `<audio>` and `<video>` with a `data-path`; once the
// page is drawn, each gets the URL the webview loads that file from. `toUrl` is Tauri's
// `convertFileSrc`, passed in so this can be tested without it.

export function loadMedia(root, toUrl) {
  for (const el of root.querySelectorAll('[data-path]')) el.src = toUrl(el.dataset.path);
}
