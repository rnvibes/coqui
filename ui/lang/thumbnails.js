// Previews of calls `@(name ...)` while they are typed, in the chat box and the note editor. What a call previews as is
// the app's to say (`preview_call`, see thumbnail.rs): the thumbnail note of its function, run with the call's own
// arguments. A call whose function has none is not previewed. A preview is asked for once the cursor leaves the call,
// and is asked again after a few seconds, so a note that changed is shown as it is now.

import { syntaxTree } from '@codemirror/language';
import { NodeProp } from '@lezer/common';
import { Facet, StateEffect } from '@codemirror/state';
import { Decoration, ViewPlugin, WidgetType } from '@codemirror/view';

const refreshed = StateEffect.define();
/** Whether the call at a position is drawn as what it shows (live mode), and so needs no preview: `(state, from) => boolean`. */
export const drawnCall = Facet.define({ combine: (given) => (state, from) => given.some((drawn) => drawn(state, from)) });

/** How long a preview is kept before it is asked for again, in ms. */
const KEEP = 5000;
/** The most previews kept. */
const MOST = 200;

/** The calls in the text, each `{ from, to, expr }` with `expr` from its `(` to its `)`. They are read from the syntax
 * tree, so `@(` in code, or escaped, is not one. */
export function callsIn(state) {
  const out = [];
  const seen = new Set();
  // the inside of a bold, italic, underline or struck span is a parse of its own, mounted in the first: read both
  const walk = (tree, offset) =>
    tree.iterate({
      enter(n) {
        const mounted = n.tree && n.tree.prop(NodeProp.mounted);
        // its positions count from the start of what it covers: a format's inside is one range after its marks
        if (mounted && n.name !== 'InlineScript') walk(mounted.tree, offset + n.from + (mounted.overlay?.[0]?.from ?? 0));
        if (n.name !== 'InlineScript' || seen.has(offset + n.from)) return;
        const from = offset + n.from;
        const to = offset + n.to;
        seen.add(from);
        out.push({ from, to, expr: state.sliceDoc(from + 1, to) });
      },
    });
  walk(syntaxTree(state), 0);
  return out.sort((a, b) => a.from - b.from);
}

class InlinePreview extends WidgetType {
  constructor(html) {
    super();
    this.html = html;
  }
  eq(other) {
    return other instanceof InlinePreview && other.html === this.html;
  }
  toDOM() {
    const span = document.createElement('span');
    span.className = 'thumbnail-inline';
    span.innerHTML = this.html; // the app's own page, built from nodes
    return span;
  }
  ignoreEvent() {
    return false;
  }
}

/**
 * The previews of `place` (`chat` or `editor`), as an editor extension. `call(command, args)` asks the app.
 */
export function thumbnailPreviews(place, call) {
  const kept = new Map(); // expr -> { at, preview }
  const asking = new Set();

  const ask = (expr, view) => {
    if (asking.has(expr)) return;
    asking.add(expr);
    void call('preview_call', { expr, place })
      .then((preview) => kept.set(expr, { at: Date.now(), preview: preview ?? null }))
      .catch(() => kept.set(expr, { at: Date.now(), preview: null }))
      .finally(() => {
        asking.delete(expr);
        if (kept.size > MOST) kept.delete(kept.keys().next().value);
        view.dispatch({ effects: refreshed.of(null) });
      });
  };

  return ViewPlugin.fromClass(
    class {
      constructor(view) {
        this.view = view;
        this.decorations = this.build(view.state);
      }
      update(u) {
        if (u.docChanged || u.selectionSet || u.transactions.some((tr) => tr.effects.length)) {
          this.decorations = this.build(u.state);
        }
      }
      build(state) {
        const marks = [];
        const head = state.selection.main.head;
        const drawn = state.facet(drawnCall);
        for (const c of callsIn(state)) {
          if (drawn(state, c.from)) continue;
          const got = kept.get(c.expr);
          const inside = head > c.from && head < c.to;
          if (!inside && (!got || Date.now() - got.at > KEEP)) ask(c.expr, this.view);
          const p = got?.preview;
          if (!p) continue;
          if (!p.ok) {
            marks.push(Decoration.mark({ class: 'thumbnail-error', attributes: { title: p.text } }).range(c.from, c.to));
          } else if (p.show === 'inline') {
            marks.push(Decoration.mark({ class: 'thumbnail-call' }).range(c.from, c.to));
            marks.push(Decoration.widget({ widget: new InlinePreview(p.html), side: 1 }).range(c.to));
          } else {
            marks.push(Decoration.mark({ class: 'thumbnail-hover', attributes: { title: p.text.slice(0, 500) } }).range(c.from, c.to));
          }
        }
        return Decoration.set(marks, true);
      }
    },
    { decorations: (v) => v.decorations },
  );
}
