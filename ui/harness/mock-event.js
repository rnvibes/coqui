// Menu events: a suite fires one with `emit('new-note')`.
// A second pane, a page in a frame, listens where the first does.
const shared = window.parent !== window ? window.parent.__listeners : null;
const listeners = (window.__listeners = shared || window.__listeners || {});

export async function listen(name, callback) {
  (listeners[name] ||= []).push(callback);
  return () => {
    listeners[name] = (listeners[name] || []).filter((f) => f !== callback);
  };
}
