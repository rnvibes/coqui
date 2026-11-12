// Completing a file path inside <image>, <audio> and <video> tags: after `path="/Users/me/Pi` the
// editor lists what the backend finds in that folder. Tab (or Enter) takes the highlighted one; a
// folder is followed by `/` and the list opens again for what is inside it.

import { EditorState } from '@codemirror/state';
import { startCompletion } from '@codemirror/autocomplete';

/** What has been typed of a media path at the end of `before` (the line up to the cursor), or null when the cursor is not in one. */
export function pathBeingTyped(before) {
  const m = /<(?:image|audio|video)\b[^<>]*?\bpath=(["'])([^"']*)$/.exec(before);
  return m ? m[2] : null;
}

/** A CodeMirror completion source asking `complete(typed)` for `[{ name, is_dir }]`. */
export function pathSource(complete) {
  return async (context) => {
    const line = context.state.doc.lineAt(context.pos);
    const typed = pathBeingTyped(line.text.slice(0, context.pos - line.from));
    if (typed === null || (!typed.startsWith('/') && !typed.startsWith('~/'))) return null;
    const choices = await complete(typed);
    if (!choices.length) return null;
    return {
      from: context.pos - (typed.length - typed.lastIndexOf('/') - 1),
      validFor: /^[^/"']*$/, // typing more of the name narrows this list; a `/` or the closing quote asks again
      options: choices.map(({ name, is_dir }) => ({
        label: is_dir ? `${name}/` : name,
        type: is_dir ? 'folder' : 'file',
        boost: is_dir ? 1 : 0, // folders stay first when the list is ranked
        apply: is_dir ? (view, _c, from, to) => {
          view.dispatch({ changes: { from, to, insert: `${name}/` }, selection: { anchor: from + name.length + 1 } });
          startCompletion(view);
        } : undefined,
      })),
    };
  };
}

/** The extension: the source, added to the editor's completions for every language. */
export function pathCompletion(complete) {
  const data = [{ autocomplete: pathSource(complete) }]; // one source, made once: a new one each time reads as a new source and restarts the list
  return EditorState.languageData.of(() => data);
}
