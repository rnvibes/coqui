// The note editor's core, shared with the journal's compact editor. Hosts supply their own mode, toolbar and saving.
import { basicSetup, EditorView } from 'codemirror';
import { Prec } from '@codemirror/state';
import { keymap } from '@codemirror/view';
import { acceptCompletion } from '@codemirror/autocomplete';
import { languageFor } from './lang/language.js';
import { listKeys, tableKeys, schemeInput } from './wysiwyg.js';
import { INLINE_FORMATS, toggleInline } from './inline-format.js';
import { pathCompletion } from './path-complete.js';
import { thumbnailPreviews } from './lang/thumbnails.js';

export function noteEditorExtensions({ contentType, call, setup = basicSetup, language = languageFor(contentType) }) {
  return [
    Prec.highest(keymap.of([{ key: 'Tab', run: acceptCompletion }])),
    language,
    listKeys(),
    tableKeys(),
    schemeInput(),
    keymap.of(INLINE_FORMATS.filter((f) => f.key).map((f) => ({
      key: f.key,
      run: (view) => {
        const { from, to } = view.state.selection.main;
        view.dispatch(toggleInline(view.state.doc.toString(), from, to, f));
        view.focus();
        return true;
      },
    }))),
    setup,
    pathCompletion((typed) => call('complete_path', { typed })),
    thumbnailPreviews('editor', call),
    EditorView.lineWrapping,
  ];
}
