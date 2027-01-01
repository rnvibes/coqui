// The record button of a chat's box. What is said is the fake's (`M.said`, and `M.saidLast` when it is stopped).

import { $, M, emit, key, message, wait } from './drive.js';

export async function runDictation() {
  const out = [];
  window.__checks = out;
  const check = (name, passed, detail) => out.push([name, Boolean(passed), passed ? '' : JSON.stringify(detail)]);
  await wait(300);
  await emit('new-chat');
  await wait(400);

  const form = () => $('#note-view .llm-composer');
  const box = () => $('.cm-content', form()).cmTile.view;
  const text = () => box().state.doc.toString();
  const cursor = () => box().state.selection.main.head;
  const record = () => $('.llm-record-btn', form());
  const send = () => $('.llm-send-btn', form());
  const sent = () => M().calls.filter((c) => (c.cmd ?? c[0]) === 'llm_chat').length;
  const put = (doc, at) => box().dispatch({ changes: { from: 0, to: text().length, insert: doc }, selection: { anchor: at } });
  const say = async (words) => {
    M().said = [words];
    await wait(120);
  };
  const press = async () => {
    record().click();
    await wait(150);
  };
  const glow = () => getComputedStyle($('.llm-composer-editor', form()));

  const calm = glow().borderColor;
  check('a microphone is beside Send', record()?.querySelector('.ph-microphone') && !record().disabled, form()?.innerHTML.slice(-400));

  await press();
  check('pressed, it is a stop button, and the box has a glow that moves', record().querySelector('.ph-stop') && glow().borderColor !== calm && glow().animationName === 'recording-breath', { border: glow().borderColor, anim: glow().animationName });
  await say('First words.');
  check('what is said is in the box while you talk', text() === 'First words.', text());
  await say('Then more.');
  check('and the next phrase goes on in the same paragraph', text() === 'First words. Then more.', text());
  key(box().contentDOM, 'Enter');
  await wait(50);
  check('Enter and Send do nothing meanwhile', !sent() && send().disabled && text() === 'First words. Then more.', { sent: sent(), text: text() });
  box().dispatch({ changes: { from: 0, insert: 'Typed: ' } });
  M().saidLast = 'The end.';
  await press();
  check('stopped: the last of it is there, nothing is sent', text() === 'Typed: First words. Then more. The end.' && !sent(), text());
  check('the cursor is at its end, in the box', cursor() === text().length && document.activeElement === box().contentDOM, { at: cursor(), of: text().length, focus: document.activeElement?.className });
  check('the glow is gone, the microphone is back and Send works', glow().borderColor !== '' && glow().animationName !== 'recording-breath' && record().querySelector('.ph-microphone') && !send().disabled, glow().animationName);
  key(box().contentDOM, 'z', { metaKey: true, ctrlKey: !/Mac/.test(navigator.platform), keyCode: 90 });
  check('one undo takes back one phrase', text() === 'Typed: First words. Then more.', text());

  // in the middle of a text
  put('before after', 6);
  M().saidLast = 'between';
  await press();
  await press();
  check('said in the middle of a text, it goes there, and the cursor after it', text() === 'before between after' && cursor() === 14, { text: text(), at: cursor() });

  // Vim: from normal mode, where the cursor is on the last letter
  $('.llm-vim-switch input', form()).click();
  await wait(50);
  put('abc', 2);
  key(box().contentDOM, 'Escape');
  box().dispatch({ selection: { anchor: 2 } });
  M().saidLast = 'def';
  await press();
  await press();
  check('with Vim keys it goes after the letter the cursor is on, and you can type on', text() === 'abc def' && cursor() === 7 && box().cm?.state.vim.insertMode, { text: text(), at: cursor(), vim: box().cm?.state.vim?.insertMode });
  $('.llm-vim-switch input', form()).click();

  // what goes wrong is said, and what was there stays
  M().noMicrophone = 'Coqui may not use the microphone.';
  await press();
  check('with no microphone it says so and is as it was', message().includes('may not use the microphone') && !record().disabled && !form().dataset.recording && text() === 'abc def', { msg: message(), text: text() });
  delete M().noMicrophone;
  M().saidLast = '';
  M().saidMissed = true;
  await press();
  await press();
  check('what was not understood is said to be missing', message().includes('not understood') && text() === 'abc def', message());
  delete M().saidMissed;

  // left while it listens
  await press();
  await emit('new-note');
  await wait(400);
  check('when the chat is left the microphone goes off, and the note now open keeps the cursor', (M().dictation.cancelled || M().dictation.stopped) && !document.activeElement?.closest('.llm-composer'), M().dictation);
  delete M().saidLast;
  return out;
}
