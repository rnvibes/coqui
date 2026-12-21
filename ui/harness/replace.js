// The Replace card of the Search tab: groups found in the search text, shown in color, and used in the replacement.
import { $, $$, M, seed, panel, command, wait } from './drive.js';

export async function runReplaceChecks() {
  const out = [];
  const check = (name, ok, detail = '') => out.push([name, Boolean(ok), detail]);
  await wait(300);
  seed('r1', 'Projects/Coqui/UI', 'a');
  seed('r2', 'Projects/Other/UI', 'b');
  seed('r3', 'Misc 2026-12', 'c');
  await command('open Projects/Coqui/UI');
  await wait(150);
  panel('notes');
  await wait(150);
  [...$$('.notes-tab')].find((b) => b.textContent === 'Search').click();
  await wait(150);
  const type = async (input, value) => {
    input.focus();
    input.value = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    await wait(350);
  };
  const find = () => $('.notes-pane:not([hidden]) input.notes-search');
  const withInput = () => $('#replace-with');
  const mode = () => $('#replace-mode');
  const marks = (wrap) => [...wrap.parentElement.querySelectorAll('.pg-mirror .pg-mark')].map((m) => `${m.className.replace('pg-mark ', '')}:${m.textContent}`);

  check('the Replace card is there, read as a glob by default', Boolean(withInput()) && mode().value === 'glob');
  await type(find(), 'Projects/*/UI');
  check('the * of a glob is drawn as group 1', marks(find()).join() === 'pg-1:*', marks(find()).join());
  await type(withInput(), 'Work/$1/UI $2');
  check('$1 is colored like the group, and $2 (there is none) is marked bad', marks(withInput()).join() === 'pg-1:$1,pg-bad:$2', marks(withInput()).join());
  check('a bad reference blocks Preview and says why', $('.replace-actions .batch-btn').disabled && /\$2/.test($('.replace-hint').textContent), $('.replace-hint').textContent);
  await type(withInput(), 'Work/$1/UI');
  check('a good replacement allows Preview', !$('.replace-actions .batch-btn').disabled);
  check('the search found both notes', $$('.search-results-table tbody tr').length === 2);
  [...$$('.search-table-bar .batch-btn')].find((b) => b.textContent === 'All').click();
  await wait(100);
  $('.replace-actions .batch-btn').click();
  await wait(200);
  const rows = $$('.replace-row.change');
  check('the preview shows each title and what it becomes', rows.length === 2 && rows[0].querySelector('.replace-after').textContent.startsWith('Work/'), rows.map((r) => r.textContent).join(' | '));
  check('what the group captured is colored in the title before', Boolean(rows[0].querySelector('.pg-mark.pg-1')));
  mode().value = 'regex';
  mode().dispatchEvent(new Event('change', { bubbles: true }));
  await type(find(), '(\\d{4})-(\\d+)');
  await type(withInput(), '$2/$1');
  check('a regex shows its own groups in color', marks(find()).join() === 'pg-1:(\\d{4}),pg-2:(\\d+)', marks(find()).join());
  check('the search itself reads the regex', $$('.search-results-table tbody tr').length === 1);
  [...$$('.search-table-bar .batch-btn')].find((b) => b.textContent === 'All').click();
  await wait(100);
  $('.replace-actions .batch-btn').click();
  await wait(200);
  check('the replacement swaps the groups', $('.replace-after')?.textContent.includes('Misc 12/2026'), $('.replace-after')?.textContent);
  return out;
}
