// The REPL's box as a terminal's (ui/repl-composer.js, docs/How to use the REPL.rana): Enter that waits for the parentheses, Tab, Ctrl-C,
// Ctrl-L, and a history that is every session's, with Ctrl-R to search it. A check is `[name, passed, detail]`.

import { $, $$, command, key, wait } from './drive.js';

export async function runReplChecks() {
  const out = [];
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  const box = () => $('#note-view .repl-composer textarea');
  const type = (text) => {
    box().value = text;
    box().setSelectionRange(text.length, text.length);
    box().dispatchEvent(new Event('input', { bubbles: true }));
  };
  const press = async (k, init = {}, ms = 300) => {
    key(box(), k, init);
    await wait(ms);
  };
  const inputs = () => $$('#note-view .note-body > pre:has(> code.language-rana-in)').map((p) => p.textContent);
  await wait(300);

  await command('repl');
  await wait(300);
  type('(define (twice x) (* 2 x))');
  await press('Enter', {}, 400);
  check('an input is logged as a line of its own, after the prompt mark', JSON.stringify(inputs()) === '["(define (twice x) (* 2 x))"]', inputs());
  const mark = $('#note-view .note-body > pre:has(> code.language-rana-in)');
  check('the mark is drawn before it', mark && getComputedStyle(mark, '::before').content.includes('›'), mark && getComputedStyle(mark, '::before').content);

  type('(twice');
  await press('Enter', {}, 100);
  check('Enter in code whose parentheses are open starts another line, and runs nothing', box().value === '(twice\n' && inputs().length === 1, { value: box().value, inputs: inputs() });

  type('(twi');
  await press('Tab', {}, 100);
  check('Tab completes a name the session defined', box().value === '(twice ', box().value);
  type('(note-q');
  await press('Tab', {}, 100);
  check('and one of Coqui’s', box().value === '(note-query ', box().value);
  type('(note:');
  await press('Tab', {}, 100);
  const listed = $('#note-view .repl-toast');
  check('several that fit are listed above the prompt', listed && !listed.hidden && /note:read/.test(listed.textContent) && box().value === '(note:', { value: box().value, said: listed?.textContent });

  type('(twice 21)');
  await press('c', { ctrlKey: true }, 50);
  check('Ctrl-C with nothing selected clears the box', box().value === '', box().value);

  type('(twice 21)');
  await press('Enter', {}, 400);
  await press('l', { ctrlKey: true }, 100);
  const shown = $$('#note-view .note-body > *').filter((n) => getComputedStyle(n).display !== 'none');
  check('Ctrl-L clears the screen, and the log keeps it', shown.length === 0 && inputs().length === 2, { shown: shown.length, inputs: inputs() });

  // another session: Up finds what the first one ran, newest first, and Ctrl-R searches it
  await command('repl');
  await wait(400);
  check('a new session starts with a clear screen of its own', inputs().length === 0, inputs());
  await press('ArrowUp', {}, 50);
  check('Up brings back the last input of the session before', box().value === '(twice 21)', box().value);
  await press('ArrowUp', {}, 50);
  check('and Up again the one before it', box().value === '(define (twice x) (* 2 x))', box().value);
  await press('ArrowDown', {}, 50);
  await press('ArrowDown', {}, 50);
  type('define');
  await press('r', { ctrlKey: true }, 50);
  check('Ctrl-R finds the latest input that holds what is typed', box().value === '(define (twice x) (* 2 x))', box().value);
  return out;
}
