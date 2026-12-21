# How WYSIWYG mode works

A way of writing a Rana note, as at a REPL: the blocks that are done are drawn as the page, and the one being written
is text, at the end. Once it is done it is drawn too, and the next is text. Backspace at the start of the block being
written opens the one above again.

## In and out

| How                                                                                               | Does                                                               |
| ------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------ |
| `A` in view mode                                                                                  | into the editor in WYSIWYG mode, the cursor at the end of the note |
| the eye in the note bar (shown as the pointer comes to the header, with the note's other buttons) | the same                                                           |
| the eye in the editor's toolbar, pressed while the mode is on                                     | in or out of the mode, staying in the editor                       |
| `:wysiwyg` (`:wy`)                                                                                | from the view, in; in the editor, in or out                        |
| Esc Esc                                                                                           | saves and goes back to the view, as always; the mode is left       |

Only a note written in Rana (`text/vnd.coqui`) has the mode; it is not offered for other types, an image, or a locked note.
The modeline says `WYSIWYG` while it is on. Everything else is the editor as it is: Vim's keys, saving, undo.

## A block is done

The parser decides, not the editor: the backend's `open_block` reads the note with one more character after it, one
that markup gives no meaning to. Where that character starts a block of its own, every block before it is done;
otherwise the block it joined is still being written (`rana::markup::open_block_with`). So:

| Block                  | Done when                                                                      |
| ---------------------- | ------------------------------------------------------------------------------ |
| heading                | a line follows it (Enter)                                                      |
| list item              | the next item starts (Enter fills its marks in), or a blank line ends the list |
| paragraph, table       | a blank line follows it, or a line that starts another block                   |
| fence, block tag, `$$` | its closer, and the line after it                                              |
| quote                  | a line that is not quoted                                                      |

Formats, links and `@(...)` in a block are text until the block is done; they are drawn with it.

The text before the block being written is drawn by `render`, as the view draws a note (its scripts run), and the page is
for reading: its controls do nothing, and a click on it puts the cursor back at the end. The last few pages drawn are
kept, so opening a block and closing it again draws nothing new.

## Backspace

At the start of the block being written, Backspace takes the newline before it, which is what made the block above it
done: that block is text again, with the cursor at its end. Pressed again it goes on deleting as usual.

## Lists

In any Rana note, WYSIWYG or not:

| Key                                | In a list item                                                                                    |
| ---------------------------------- | ------------------------------------------------------------------------------------------------- |
| Enter                              | the same marks, no space yet: add or Backspace one to change level. A task gives `+* [ ] `        |
| Enter in an empty item             | one level out (the last mark goes); at the top, out of the list, with the blank line that ends it |
| Backspace on a task just filled in | its marks go in one stroke, and the cursor is back at the end of the item above                   |
| Tab                                | one level in, by one more of the item's last mark, up to one level deeper than the item above     |
| Shift-Tab                          | one level out                                                                                     |

Marks inside a fence or a raw body are text, and these keys leave them alone.

## Tables

In any Rana note, WYSIWYG or not, in a row that starts with `|`:

| Key                                | In a table row                                                                                            |
| ---------------------------------- | --------------------------------------------------------------------------------------------------------- |
| Tab                                | the next cell, the cursor after its text; from the last cell, the first of the row below, or a new row    |
| Shift-Tab                          | the cell before; from the first cell, the last of the row above                                           |
| Enter at the end of a row          | a new empty row under it, as wide as it cell by cell. Under a row that is the whole table, the dashes too |
| Enter in any other cell            | the same cell of the row below, or of a new row when there is none                                        |
| Enter in a blank row at the bottom | out of the table: the row goes, and the blank line that ends the table is left                            |

Tab and Enter step over the row of dashes. A `|` in backticks, in an `@(...)` or escaped is not a cell's edge. Enter
before the first bar, and Shift-Enter anywhere, is a newline. Alt Alt lines the columns up again ([Hotkeys](Hotkeys.md)).

## Scheme mode

Inside an `@(` that is not closed at the cursor, the cursor is a `)` instead of a bar, the closer still to come, and Enter is a newline: an
expression can run over lines, until a blank line, which no expression crosses. Its parentheses and brackets are coloured
by how deep they are, five colours over and over (`--rainbow-0` to `--rainbow-4` in a theme); a closer with nothing to
close is underlined in the error's colour. The `)` that closes the first `(` ends the mode. The same colours are in every
script: `<script>` bodies, closed `@(...)`s, and Scheme notes.

## Where it is

| File                                                | Has                                                                                                                                               |
| --------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ui/wysiwyg.js`                                     | the list and table keys, Scheme mode and the mode itself (a field with the split, a block widget over the done text, and the call to the backend) |
| `src-tauri/src/note/render.rs`                      | the `open_block` command, in UTF-16 units as the editor counts                                                                                    |
| `rana/src/markup/mod.rs`                            | `open_block_with`: where each top-level block and list item starts, from the parse                                                                |
| `ui/test/wysiwyg.test.mjs`, `ui/harness/wysiwyg.js` | the checks (`?suite=wysiwyg` in the harness)                                                                                                      |
