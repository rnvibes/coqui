import { el } from './dom.js';

/**
 * Where the last finished block of `text` (from `from`) ends: just after the last blank line that is not inside a
 * code fence. -1 when there is none yet. Exported for unit testing.
 */
export function blockEnd(text, from = 0) {
  let end = -1;
  let fences = 0;
  let at = from;
  while (at < text.length) {
    const nl = text.indexOf('\n', at);
    const lineEnd = nl === -1 ? text.length : nl;
    const line = text.slice(at, lineEnd);
    if (/^\s*(```|~~~)/.test(line)) fences += 1;
    // a blank line outside a fence closes the block before it, once something (not just blanks) came before it
    if (nl !== -1 && fences % 2 === 0 && line.trim() === '' && text.slice(from, at).trim() !== '') end = nl + 1;
    if (nl === -1) break;
    at = nl + 1;
  }
  return end;
}

/**
 * A reply as it arrives: the model's thoughts and its answer drawn smoothly, a frame at a time.
 *
 * A finished block (up to a blank line, never inside a code fence) is rendered once, by `render`, and then left alone.
 * What follows it is shown as plain text and grows with each frame, so nothing already drawn is torn down and rebuilt.
 * The page follows the end only while it was already at the end. The final page is drawn by the caller when the turn
 * is over, so a block that reads differently on its own (a numbered list split by a blank line) is made right then.
 *
 * `box` holds the lanes; `scroller` is what scrolls; `render(markdown)` gives HTML; `decorate(element)` wires it.
 */
export function createChatStream({ box, scroller, render, decorate }) {
  const lanes = {
    thought: makeLane('thought', () => {
      const e = document.createElement('thought');
      box.prepend(e);
      return e;
    }),
    delta: makeLane('delta', () => {
      const e = el('div', '', { className: 'llm-stream-body' });
      box.append(e);
      return e;
    }),
  };
  let frame = 0;
  let live = true;
  let busy = false;

  function makeLane(kind, make) {
    return { kind, make, root: null, done: null, tail: null, text: '', shown: 0, pending: false };
  }

  function atEnd() {
    if (!box.isConnected) return false; // the chat is not the page now
    return scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
  }

  function ensure(lane) {
    if (lane.root) return;
    lane.root = lane.make();
    lane.done = el('div', '', { className: 'llm-stream-done' });
    lane.tail = el('div', '', { className: 'llm-stream-tail' });
    lane.root.append(lane.done, lane.tail);
  }

  function paintTail(lane) {
    ensure(lane);
    const rest = lane.text.slice(lane.shown);
    if (lane.tail.textContent !== rest) lane.tail.textContent = rest;
  }

  /** Render the next finished block of a lane, if it has one; the tail then shrinks to what follows it. */
  async function commit(lane) {
    if (lane.pending) return;
    const end = blockEnd(lane.text, lane.shown);
    if (end <= lane.shown) return;
    const markdown = lane.text.slice(lane.shown, end);
    lane.pending = true;
    busy = true;
    let html = null;
    try {
      html = await render(markdown);
    } catch {
      html = null; // a failed render leaves the block in the tail as plain text; the final page draws it
    }
    lane.pending = false;
    busy = false;
    if (!live) return;
    if (html !== null) {
      const stick = atEnd();
      const piece = el('div');
      piece.innerHTML = html;
      decorate(piece);
      ensure(lane);
      lane.done.append(...piece.childNodes);
      lane.shown = end;
      paintTail(lane);
      if (stick) scroller.scrollTop = scroller.scrollHeight;
    }
    schedule(); // more may have arrived meanwhile
  }

  function draw() {
    frame = 0;
    if (!live) return;
    const stick = atEnd();
    for (const lane of Object.values(lanes)) {
      if (lane.text.length === 0) continue;
      paintTail(lane);
      void commit(lane);
    }
    if (stick) scroller.scrollTop = scroller.scrollHeight;
  }

  function schedule() {
    if (!frame && live) frame = requestAnimationFrame(draw);
  }

  return {
    /** Some more of the reply: `kind` is 'thought' or 'delta'. */
    push(kind, text) {
      const lane = lanes[kind];
      if (!lane || !live) return;
      lane.text += text;
      schedule();
    },
    /** Whether a block is being rendered. */
    get busy() {
      return busy;
    },
    /** The turn is over: stop drawing. */
    stop() {
      live = false;
      if (frame) cancelAnimationFrame(frame);
      frame = 0;
    },
  };
}
