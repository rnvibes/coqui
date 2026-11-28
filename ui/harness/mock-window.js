// The window, faked: the page asks whether it is full screen (titlebar.js), and it never is.
export function getCurrentWindow() {
  return { isFullscreen: async () => false };
}
