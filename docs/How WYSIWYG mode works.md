# How WYSIWYG mode works

A note is locked while you read it. Unlock it and you edit it in place, as it looks on the page; lock it and it is saved.

| How                                                     | Does                                                       |
| ------------------------------------------------------- | ---------------------------------------------------------- |
| the lock at the left of the note's header               | unlocks the note                                           |
| the open lock, in the same place                        | saves the note and locks it                                |
| `i` or `A` in view mode, `:wysiwyg` (`:wy`), `:e Title` | unlock it too                                              |
| the `</>` beside the lock, Cmd+Shift+I, `:source`       | the note as the plain Rana text it is written in, and back |
| Esc Esc                                                 | saves and locks, as always                                 |

## Let the model write on

Press Cmd+Shift+Enter while editing and the model writes one sentence at the cursor, then waits. Press it again for the next.
If the text ends on a question it is answered, and if not it is gone on with. The sentence types itself out as the model
gives it; it is part of the note, and is saved, once it is whole.

- The model reads what is before the cursor, and nothing after it. What is after it stays as it is.
- In a word, the sentence goes in after the word. With text selected, it goes in after the selection.
- A list item, a heading, a table or a block of code comes whole.
- Change what is before the cursor, or move the cursor, and the next press begins afresh from the text as it is now.
- One undo takes back one sentence.
- When the text is too long for the model, all but the end of it is summarized first, which takes a while.
- It is the model set for new chats: `:model-setup` chooses it. What it writes is text: its scripts do not run.

## What it looks like unlocked

This is live mode: all of a Rana note can be edited, and it is read as its page. Marks are hidden, and are text again where
the cursor or the selection is. To see all of the marks, press the `</>` beside the
lock. Every edit begins drawn, whatever the last one was.

| What                                                                          | Drawn as                                            | Is text again when the cursor is |
| ----------------------------------------------------------------------------- | --------------------------------------------------- | -------------------------------- |
| heading                                                                       | its text, in its size                               | on its line                      |
| bold, italic, underline, strikethrough, subscript, superscript, code, escapes | the text without the marks                          | in it or beside it               |
| `[[Title]]`, `[[Label\\|Title]]`                                              | the label, as a link                                | in it or beside it               |
| quote                                                                         | its text beside a bar                               | at its `>`                       |
| list item                                                                     | a bullet, or its number                             | at its marks                     |
| task                                                                          | a box: a click ticks it in the text, as in the view | at its marks                     |
| `@(...)`, `{{...}}`, `<image/>`, `$...$`                                      | what it shows in the view                           | in it or beside it               |
| a table, a fence, `$$` math, `---`, a tag and body                            | what it shows in the view                           | on its lines                     |

A click on a link follows it, as in the view; Alt-click puts the cursor in it instead. Of tags in one another, the
outermost is drawn; while the cursor is in it, it is text, and so are the tags in it, but the rest of what is in it (math,
tables, `@(...)`) is still drawn. A tag over several lines that does not start its line stays text, and so does a fence or
a table in a quote, and a tag that is not closed. While the older mode is on, it has the editor, and
live mode comes back after it.

What a part shows is asked of the backend a moment after the writing pauses. The whole note
is drawn for it, as the view draws it, so that an expression has what the scripts before it defined. Nothing is run
while the cursor is in an `@(...)` or a `<script>`: it is once the cursor leaves. One that shows nothing, such as a
definition, stays text, and one that fails shows why. A click on what is drawn opens its text, in a table at the
cell that was clicked, and the arrow keys (and `j` and `k`) go into it.

## The older mode

`:wysiwyg-old` is another way of writing, as at a REPL: the blocks that are done are drawn as the page, and the one being
written is text, at the end. Once it is done it is drawn too, and the next is text. Backspace at the start of the block
being written opens the one above again. The same command leaves it, and so does Esc Esc. The modeline says `WYSIWYG` while
it is on.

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

| Key                                | In a table row                                                                                                                                 |
| ---------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| Tab                                | the next cell, the cursor after its text, opened if the row does not have it yet; from the last cell, the first of the row below, or a new row |
| Shift-Tab                          | the cell before; from the first cell, the last of the row above                                                                                |
| Enter at the end of a row          | a new row under it: its first bar, and the rest is yours. Under a row that is the whole table, the dashes too                                  |
| Enter in any other cell            | the same cell of the row below, or of a new row when there is none                                                                             |
| Enter in a blank row at the bottom | (or one that is only its first bar) out of the table: the row goes, and the blank line that ends the table is left                             |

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
| `ui/live.js`                                        | live mode: what is hidden and drawn (`liveMarks`), and the editor extension that does it                                                          |
| `src-tauri/src/note/render.rs`                      | the `open_block` and `live_parts` commands, in UTF-16 units as the editor counts                                                                  |
| `src-tauri/src/markup/live.rs`                      | what each `@(...)`, `{{...}}`, table, tag and the like of a note shows, taken out of its page                                                     |
| `rana/src/markup/mod.rs`                            | `open_block_with`: where each top-level block and list item starts, from the parse                                                                |
| `ui/test/wysiwyg.test.mjs`, `ui/harness/wysiwyg.js` | the checks (`?suite=wysiwyg` in the harness)                                                                                                      |
| `ui/test/live.test.mjs`, `ui/harness/live.js`       | live mode's (`?suite=live`)                                                                                                                       |
