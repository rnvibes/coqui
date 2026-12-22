// Quitting is two steps: `:q` asks the app to close (with a vault open, Rust has the shell log out of every vault; at the
// login screen it quits), and logging out closes the page's own vault, asking first for a scratch vault with notes.
import { Vim, getCM } from '@replit/codemirror-vim';
import { $, M, button, command, editor, escEsc, key, wait, editing } from './drive.js';

export async function runQuitChecks() {
  const out = [];
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  await wait(300);
  if (editing()) await escEsc();
  const quits = () => M().calls.filter(([c]) => c === 'session_request_quit').length;
  const locks = () => M().calls.filter(([c]) => c === 'lock').length;
  let asked = quits();
  await command('q');
  await wait(100);
  check(':q asks the app to close', quits() === asked + 1, quits() - asked);
  asked = quits();
  await command('quit');
  await wait(100);
  check(':quit is the same', quits() === asked + 1, quits() - asked);
  key(document.body, 'i');
  await wait(150);
  asked = quits();
  Vim.handleEx(getCM(editor()), 'q');
  await wait(150);
  check(':q in the editor is the same', quits() === asked + 1, quits() - asked);
  await escEsc();
  const page = window.coquiPage;
  let locked = locks();
  const cancelled = page?.logout();
  await wait(100);
  check('log out of a scratch vault: asks first, saying it will be lost', $('dialog')?.open && $('dialog').textContent.includes('only in memory') && !!button('Discard'), $('dialog')?.textContent);
  button('Cancel')?.click();
  check('log out: Cancel keeps the vault', (await cancelled) === false && locks() === locked, { locks: locks() - locked });
  const discarded = page?.logout();
  await wait(100);
  button('Discard')?.click();
  check('log out: Discard closes it', (await discarded) === true && locks() === locked + 1, { locks: locks() - locked });
  await wait(300);
  locked = locks();
  const empty = window.coquiPage;
  const quiet = await empty?.logout({ discard: true });
  await wait(100);
  check('log out: a scratch vault with no notes of its own goes without asking', quiet === true && locks() === locked + 1 && !$('dialog[open]'), { quiet, locks: locks() - locked });
  return out;
}
