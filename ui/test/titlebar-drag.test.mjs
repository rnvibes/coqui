// A press on the sidebar's bare background moves the window; one on what is drawn in it does not (ui/titlebar.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';

// just enough of the DOM for dragsWindow: elements with attributes, text, parents, matches and closest
class Node_ {
  constructor(tag, attrs = {}, text = '') {
    this.nodeType = 1;
    this.tag = tag;
    this.attrs = attrs;
    this.childNodes = text ? [{ nodeType: 3, textContent: text }] : [];
    this.parentElement = null;
    this.clientWidth = 100;
    this.clientHeight = 100;
    this.scrollWidth = 100;
    this.scrollHeight = 100;
  }
  add(child) { child.parentElement = this; this.childNodes.push(child); return child; }
  getAttribute(n) { return n in this.attrs ? this.attrs[n] : null; }
  contains(n) { for (let x = n; x; x = x.parentElement) if (x === this) return true; return false; }
  matches(sel) {
    return sel.split(',').map((s) => s.trim()).some((s) => {
      if (s.startsWith('.')) return (this.attrs.class ?? '').split(' ').includes(s.slice(1));
      const attr = s.match(/^(\w*)\[([\w-]+)(?:="([^"]*)")?\]$/);
      if (attr) return (!attr[1] || attr[1] === this.tag) && attr[2] in this.attrs && (attr[3] === undefined || this.attrs[attr[2]] === attr[3]);
      return s === this.tag;
    });
  }
  closest(sel) { for (let x = this; x; x = x.parentElement) if (x.matches(sel)) return x; return null; }
}

const { dragsWindow } = await import('../titlebar.js');

test('the sidebar background moves the window, what is drawn in it does not', () => {
  const aside = new Node_('aside', { 'data-tauri-drag-region': 'background' });
  const panel = aside.add(new Node_('section', { class: 'aside-panel' }));
  const pane = panel.add(new Node_('div'));
  const legend = pane.add(new Node_('legend', {}, 'Title'));
  const button = pane.add(new Node_('button', {}, '/'));
  const row = pane.add(new Node_('li'));
  const link = row.add(new Node_('a', {}, 'A note'));
  const file = pane.add(new Node_('span', {}, 'file.txt'));
  const resizer = aside.add(new Node_('div', { class: 'aside-resizer' }));
  assert.ok(dragsWindow(aside));
  assert.ok(dragsWindow(panel));
  assert.ok(dragsWindow(pane));
  for (const n of [legend, button, row, link, file, resizer]) assert.ok(!dragsWindow(n), n.tag);
});

test('a scrollbar of the sidebar scrolls it', () => {
  const aside = new Node_('aside', { 'data-tauri-drag-region': 'background' });
  const list = aside.add(new Node_('div'));
  list.scrollHeight = 400;
  assert.ok(dragsWindow(list, { x: 50, y: 50 }));
  assert.ok(!dragsWindow(list, { x: 100, y: 50 }));
});
