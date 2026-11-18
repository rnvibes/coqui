/**
 * The page's side of Coqui's events (see `src-tauri/src/events.rs`): one channel, and each event goes to whoever asked for its
 * topic. A new kind of event is a topic someone listens for, not another `listen`.
 *
 * `listen` is Tauri's (or the harness's fake). `on(topic, handler)` gives back a function that stops that handler. A handler
 * that throws is reported and does not keep the others, or the next event, from being heard.
 */
export const CHANNEL = 'coqui:event';

export function createEvents(listen) {
  const handlers = new Map(); // topic -> Set of handlers

  /** Give `event` (`{ topic, payload }`) to what listens for its topic. */
  function dispatch(event) {
    if (!event || typeof event.topic !== 'string') return;
    for (const handler of [...(handlers.get(event.topic) ?? [])]) {
      try {
        handler(event.payload ?? {}, event);
      } catch (e) {
        console.error(`event ${event.topic}:`, e);
      }
    }
  }

  const stopListening = listen(CHANNEL, ({ payload }) => dispatch(payload));

  return {
    on(topic, handler) {
      if (!handlers.has(topic)) handlers.set(topic, new Set());
      handlers.get(topic).add(handler);
      return () => handlers.get(topic)?.delete(handler);
    },
    dispatch,
    /** Stop hearing events at all. */
    dispose() {
      handlers.clear();
      Promise.resolve(stopListening).then((off) => off());
    },
  };
}
