// Esc, Esc as a double click: the first Esc is Vim's (insert to normal). A
// second Esc within the window leaves the editor for the rendered view. After
// the window, the next Esc is just a first one again.

export const DOUBLE_ESC_MS = 400;

export class DoubleEsc {
  constructor(windowMs = DOUBLE_ESC_MS, now = () => performance.now()) {
    this.windowMs = windowMs;
    this.now = now;
    this.last = null;
  }

  /** Register an Esc. True when it is the second of a double. */
  press() {
    const t = this.now();
    if (this.last !== null && t - this.last <= this.windowMs) {
      this.last = null;
      return true;
    }
    this.last = t;
    return false;
  }

  reset() {
    this.last = null;
  }
}
