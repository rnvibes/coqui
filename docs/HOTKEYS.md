# Hotkeys

A note is in one of two modes. **View** shows the rendered page. **Edit** shows the
editor (CodeMirror with Vim keys). On macOS, Alt is the Option key.

## `i`: view to edit

In view mode, press `i` to open the editor on the note. The cursor goes straight into
Vim's insert mode.

- Only in view mode, and only when the focus is not in a field, the editor or a dialog.
- Not with Cmd, Ctrl or Alt held.

## Esc Esc: edit to view

Press Esc twice quickly (within 400 ms) in the editor. The note is saved and the
rendered page comes back. If it cannot be saved, you stay in the editor and the
reason is shown.

- The first Esc is Vim's own: insert mode to normal mode. A second Esc after the
  window has passed is just another first Esc.
- The double press is consumed: the next Esc starts over.

## Alt Alt: toggle symbols in scripts

Press Alt twice quickly in the editor. In every `<script>` of the note, plain words
become their symbols, or the reverse:

| Word | Symbol |
|---|---|
| `lambda` | `λ` |
| `->` | `→` |
| `<=` | `≤` |
| `>=` | `≥` |
| `!=` | `≠` |
| `sqrt` | `√` |

- If any code in the scripts still has a plain word, every one becomes its symbol.
  When none is left, every symbol goes back to its word. Pressing it twice gives back
  exactly what was written.
- Only script code changes: prose, strings, comments, characters, and scripts shown in
  `<code>` or backticks are left alone. Whole words only: `string->symbol` is not touched.
- Any other key between the two presses cancels it.
- The change is one edit, so the cursor and undo history stay where they were.
- A script means the same either way: the reader takes symbols as the words they stand for.

## Also

| Keys | Where | Does |
|---|---|---|
| `:` | view | open a command line: `:w`, `:saveas`, `:lock`, `:open Title` |
| `:w`, `:saveas`, `:lock`, `:open Title` | editor (Vim) | the same commands |
| Esc | command line | close it |
| Cmd+N | anywhere | new note, in the editor, cursor on the title |
| Cmd+S | anywhere | scratch vault: save it with a passphrase; saved vault: save the note |
| Cmd+B, Cmd+I, Cmd+U | editor | bold, italic, underline the selection (again to take it off) |
