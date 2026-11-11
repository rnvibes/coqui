// Math: the backend writes each `<math>` as an element holding its TeX; once the
// page is drawn, KaTeX sets them. `render` is KaTeX's `render(tex, element, options)`,
// passed in so this can be tested without it.

export const MATH_OPTIONS = {
  throwOnError: true, // a mistake in the TeX leaves the TeX showing, with the reason on hover
  trust: false, // no \href, \url, \includegraphics or the like
  strict: 'ignore',
  output: 'htmlAndMathml',
};

/** Set every math element under `root`: a `div` is a display equation, a `span` is inline. */
export function renderMath(root, render) {
  for (const el of root.querySelectorAll('.math[data-math]')) {
    try {
      render(el.dataset.math, el, { ...MATH_OPTIONS, displayMode: el.tagName === 'DIV' });
    } catch (e) {
      el.classList.add('math-error');
      el.title = String((e && e.message) || e);
    }
  }
}
