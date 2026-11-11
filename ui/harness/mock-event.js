// Menu events: a suite fires one with `emit('new-note')`.
const listeners = (window.__listeners = window.__listeners || {});

export async function listen(name, callback) {
  (listeners[name] ||= []).push(callback);
  return () => {
    listeners[name] = (listeners[name] || []).filter((f) => f !== callback);
  };
}
