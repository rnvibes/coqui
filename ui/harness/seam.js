// Unlocking a note and locking it again moves nothing: each block of the page is where it was, and so is the well.
// The page here is drawn as the backend draws it (the fake one draws plain text). A check is `[name, passed, detail]`.

import { $, command, editor, seed, wait } from './drive.js';

const BLOCKS = [
  ['# Title one', '<h1>Title one</h1>'],
  ['First with **bold** and `code` here.', '<p>First with <strong>bold</strong> and <code>code</code> here.</p>'],
  ['Second.', '<p>Second.</p>'],
  ['## Section', '<h2>Section</h2>'],
  ['Intro line:', '<p>Intro line:</p>'],
  ['* apple\n* pear', '<ul><li>apple</li><li>pear</li></ul>'],
  ['After list.', '<p>After list.</p>'],
  ['| Drug | Dose |\n|---|---|\n| A | 1 g |', '<table><thead><tr><th>Drug</th><th>Dose</th></tr></thead><tbody><tr><td>A</td><td>1 g</td></tr></tbody></table>'],
  ['After table.', '<p>After table.</p>'],
  ['> quoted words', '<blockquote><p>quoted words</p></blockquote>'],
  ['After quote.', '<p>After quote.</p>'],
  ['```js\nlet a = 1;\n```', '<pre><code class="language-js">let a = 1;</code></pre>'],
  ['After code.', '<p>After code.</p>'],
  ['---', '<hr>'],
  ['After rule.', '<p>After rule.</p>'],
  ['### Third', '<h3>Third</h3>'],
  ['+ one\n+ two', '<ol><li>one</li><li>two</li></ol>'],
  ['end', '<p>end</p>'],
];
const WORDS = ['Title one', 'First with', 'Second.', 'Section', 'Intro', 'apple', 'pear', 'After list', 'Drug', '1 g', 'After table', 'quoted', 'After quote', 'let', 'After code', 'After rule', 'Third', 'one', 'two', 'end'];

/** Where each of the words is in `root`, on the screen. */
function placesIn(root) {
  const out = {};
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    for (const w of WORDS) {
      if (w in out || !n.data.trim().startsWith(w)) continue;
      const range = document.createRange();
      range.setStart(n, n.data.indexOf(w));
      range.setEnd(n, n.data.indexOf(w) + w.length);
      const { x, y } = range.getBoundingClientRect();
      out[w] = [x, y];
    }
  }
  return out;
}

export async function runSeamChecks() {
  const out = [];
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  const box = (s) => { const b = $(s).getBoundingClientRect(); return { x: b.x, top: b.top, width: b.width, bottom: b.bottom }; };
  await wait(300);
  const SRC = BLOCKS.map(([text]) => text).join('\n\n');
  const HTML = BLOCKS.map(([, html]) => html).join('');
  const filler = (n) => Array.from({ length: n }, (_, i) => `Filler ${i}`);
  seed('SM', 'Seam', SRC);
  seed('LG', 'Long', [...filler(80), SRC].join('\n\n'));
  seed('SH', 'Short', 'one line');

  const compare = async (title, html, scroll) => {
    await command(`open ${title}`);
    await wait(200);
    if (html) $('#note-view .note-body').innerHTML = html;
    if (scroll) $('#note-view').scrollTop = 99999;
    const was = placesIn($('#note-view .note-body'));
    const lock = box('#note-view .note-edit-lock');
    const height = $('#note-view').scrollHeight;
    const well = box('.note-meta');
    $('#note-view .note-edit-lock').click();
    await wait(800);
    const is = placesIn($('#note-edit .cm-content'));
    const moved = Object.entries(was).filter(([w, [x, y]]) => !is[w] || Math.abs(is[w][0] - x) > 1.5 || Math.abs(is[w][1] - y) > 1.5).map(([w, at]) => [w, at, is[w]]);
    check(`${title}: every block is where it was`, moved.length === 0, moved);
    const now = box('#note-edit .note-edit-lock');
    check(`${title}: so is the lock`, Math.abs(now.x - lock.x) < 1 && Math.abs(now.top - lock.top) < 1, { lock, now });
    check(`${title}: the page is as long as it was`, Math.abs($('#note-edit').scrollHeight - height) < 3, [height, $('#note-edit').scrollHeight]);
    const foot = { ...box('.note-edit-meta'), top: box('.note-edit-toolbar').top };
    if (!html || scroll) check(`${title}: so is the well`, ['x', 'top', 'width', 'bottom'].every((k) => Math.abs(foot[k] - well[k]) < 2), { well, foot });
  };
  await compare('Short', '', false);
  check('no outline around the editor', getComputedStyle(editor().dom).outlineStyle === 'none', getComputedStyle(editor().dom).outline);
  $('#note-edit .note-edit-lock').click();
  await wait(300);
  await compare('Seam', HTML, false);
  $('#note-edit .note-edit-lock').click();
  await wait(300);
  await compare('Long', filler(80).map((t) => `<p>${t}</p>`).join('') + HTML, true);
  const at = $('#note-edit').scrollTop;
  $('#note-edit .note-edit-lock').click();
  await wait(300);
  check('locked again: the page is scrolled to where the editor was, as far as it goes', Math.abs($('#note-view').scrollTop - Math.min(at, $('#note-view').scrollHeight - $('#note-view').clientHeight)) < 3, [at, $('#note-view').scrollTop]);
  return out;
}
