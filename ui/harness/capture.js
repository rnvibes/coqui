// Capture exercises the real note editor with the native window actions faked by mock-core.
import { undo } from '@codemirror/commands';
import { $, M, button, editor, emit, key, setDoc, wait } from './drive.js';

export async function runCaptureChecks() {
  const out = [];
  const check = (name, ok, detail = '') => out.push([name, Boolean(ok), String(detail)]);
  for (let n = 0; n < 50 && !$('.cm-content'); n++) await wait(50);
  check('capture focuses the shared editor in insert mode', Boolean($('.cm-content')) && document.activeElement === $('.cm-content'));
  button('Save').click();
  await wait(120);
  check('a blank save creates no note', M().notes.size === 0);
  await emit('capture:focus');
  await wait(150);
  setDoc('An idea\n\n**Rana text**');
  editor().dispatch({ selection: { anchor: 3 } });
  const oldEditor = editor();
  button('Preview').click();
  await wait(150);
  check('preview renders without saving a note', !M().notes.size && !M().calls.some(([c]) => c === 'save_note'));
  button('Edit').click();
  await wait(100);
  check('Edit restores the same editor and selection', editor() === oldEditor && editor().state.selection.main.anchor === 3);
  undo(editor());
  check('undo survives the preview round trip', editor().state.doc.toString() === '');
  setDoc('Kept after a failed save');
  M().fail.save_note = 'forced save failure';
  button('Save').click();
  await wait(150);
  check('failed save retains the draft and displays the error', editor().state.doc.toString() === 'Kept after a failed save' && document.body.textContent.includes('forced save failure'));
  delete M().fail.save_note;
  M().delay.save_note = () => 150;
  button('Save').click();
  key(document.body, 'Enter', { metaKey: true });
  key(document.body, 'Enter', { metaKey: true });
  setDoc('An edit attempted during the save');
  check('saving freezes editor transactions and formatting controls', editor().state.doc.toString() === 'Kept after a failed save' && button('Bold').disabled);
  await wait(350);
  check('repeated save shares one in-flight operation', M().notes.size === 1 && M().calls.filter(([c]) => c === 'save_note').length === 2);
  check('successful save dismisses and releases the draft', M().captureHidden === true && M().captureDirty === false && !$('.cm-content'));
  return out;
}
