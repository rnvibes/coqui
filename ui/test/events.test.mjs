import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createEvents, CHANNEL } from '../events.js';
import { toastPlace } from '../toast.js';

/** A fake `listen`: remembers the callback, and `send` calls it the way Tauri does, with `{ payload }`. */
function fakeListen() {
  let callback = null;
  let stopped = false;
  return {
    listen: (name, cb) => {
      assert.equal(name, CHANNEL);
      callback = cb;
      return Promise.resolve(() => (stopped = true));
    },
    send: (event) => callback({ payload: event }),
    get stopped() {
      return stopped;
    },
  };
}

test('an event goes to what listens for its topic, with its payload, and to nothing else', () => {
  const fake = fakeListen();
  const events = createEvents(fake.listen);
  const seen = [];
  events.on('display', (payload) => seen.push(['display', payload]));
  events.on('other', (payload) => seen.push(['other', payload]));
  fake.send({ topic: 'display', payload: { kind: 'toast', text: 'hi' } });
  assert.deepEqual(seen, [['display', { kind: 'toast', text: 'hi' }]]);
});

test('every handler of a topic hears it, and one that throws does not stop the rest', () => {
  const fake = fakeListen();
  const events = createEvents(fake.listen);
  const quiet = console.error;
  console.error = () => {};
  try {
    const seen = [];
    events.on('t', () => {
      throw new Error('boom');
    });
    events.on('t', () => seen.push('second'));
    fake.send({ topic: 't', payload: {} });
    fake.send({ topic: 't', payload: {} });
    assert.deepEqual(seen, ['second', 'second'], 'and the next event is heard too');
  } finally {
    console.error = quiet;
  }
});

test('a handler that is stopped hears no more, and a malformed event is ignored', () => {
  const fake = fakeListen();
  const events = createEvents(fake.listen);
  let heard = 0;
  const off = events.on('t', () => (heard += 1));
  fake.send({ topic: 't', payload: {} });
  off();
  fake.send({ topic: 't', payload: {} });
  fake.send(null);
  fake.send({ payload: {} });
  assert.equal(heard, 1);
});

test('disposing stops listening on the channel', async () => {
  const fake = fakeListen();
  createEvents(fake.listen).dispose();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(fake.stopped, true);
});

test('a toast goes where it is told, beside the pointer, or in the middle, and never outside the window', () => {
  const view = { width: 800, height: 600 };
  const size = { width: 100, height: 30 };
  assert.deepEqual(toastPlace({ x: 100, y: 300 }, size, view, null), { left: 100, top: 300 });
  assert.deepEqual(toastPlace({}, size, view, { x: 150, y: 120 }), { left: 162, top: 132 });
  assert.deepEqual(toastPlace({}, size, view, null), { left: 350, top: 285 });
  assert.deepEqual(toastPlace({ x: 790, y: 590 }, size, view, null), { left: 692, top: 562 }, 'pulled back inside the right and bottom edges');
  assert.deepEqual(toastPlace({ x: -50, y: -9 }, size, view, null), { left: 8, top: 8 });
  assert.deepEqual(toastPlace({ x: 100 }, size, view, { x: 10, y: 10 }), { left: 22, top: 22 }, 'one coordinate is not a place');
});
