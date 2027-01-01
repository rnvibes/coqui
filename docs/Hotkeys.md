# Hotkeys

A note is in one of two modes. **View** shows the rendered page. **Edit** shows the
editor (CodeMirror with Vim keys). On macOS, Alt is the Option key.

## `i`: view to edit

In view mode, press `i` to open the editor on the note. The cursor goes straight into
Vim's insert mode.

- Only in view mode, and only when the focus is not in a field, the editor or a dialog.
- Not with Cmd, Ctrl or Alt held.

## `A`: unlock and edit

In view mode, press `A` to unlock the note and edit it in place, as it looks on the page ([How WYSIWYG mode works](How%20WYSIWYG%20mode%20works.md)). The
lock at the left of the note's header does the same, and locks it again; so does `:wysiwyg`.

## Two panes

A second pane shows another note, or the same one, beside the first or under it. Each pane has its own editor, history and
status line. The one with the focus is where the sidebar, the menus and the keys go; the other's status line is dimmed.

| Keys                           | Does                                                                                         |
| ------------------------------ | -------------------------------------------------------------------------------------------- |
| `:vsp`, `:vsp Title`           | a second pane beside this one, on this note or that one; the Side by Side button does it too |
| `:sp`, `:sp Title`             | a second pane under this one                                                                 |
| Ctrl-W `h` `l`, Ctrl-W `k` `j` | to the pane on the left or right, or above or below                                          |
| Ctrl-W `w`                     | to the other pane                                                                            |
| `:q`, `:c`, Ctrl-W `q`         | save and close this pane; with one pane, `:q` and `:c` do as they always did                 |
| `:only`, Ctrl-W `o`            | save and close the other pane; so does the Side by Side button                               |
| Ctrl-W `v`, Ctrl-W `s`         | `:vsp` and `:sp`                                                                             |

- Ctrl-W is for the panes in view mode, and in the editor in Vim's normal mode. While typing it still takes back the last word.
- `:vsp` with the panes one over the other puts them side by side, and `:sp` the other way.
- A note open in both is the same note: what is saved in one is shown in the other.
- Drag the border between them to resize; double-click it to centre it.
- Files and the calendar open in the first pane.

## Lists, tables and Scheme in the editor

In a list item, Enter starts the next item with the same marks (type the space after them), Tab and Shift-Tab go a level in and out, and Enter in an
empty item goes a level out (at the top, out of the list). In a table row, Tab and Shift-Tab go from cell to cell, Enter
at the end of a row starts the next one (in a blank row at the bottom, out of the table), and Enter in a cell goes to the
same cell of the row below. Inside an open `@(`, Enter is a newline and the cursor is a `)`. See *Lists* and *Tables* in
[How WYSIWYG mode works](How%20WYSIWYG%20mode%20works.md).

## Esc Esc: edit to view

Press Esc twice quickly (within 400 ms) in the editor. The note is saved and the
rendered page comes back. If it cannot be saved, you stay in the editor and the
reason is shown.

- The first Esc is Vim's own: insert mode to normal mode. A second Esc after the window has passed is just another first Esc.
- The double press is consumed: the next Esc starts over.
- It only ever backs out of the editor. In the view, Esc does nothing, however often it is pressed.
- A new note nothing was written in (no title, text, tags or fields) is not kept: Esc Esc goes back to the view of the
    note that was on show before it.

## Alt Alt: the formatter

Press Alt twice quickly in the editor. It does two things.

**Tables.** The pipes of every table written in the note's own text are lined up: each column as wide as its
widest cell, the text placed as its column is aligned (a `---:` column is padded on the left, so numbers end
together), and the row of dashes redrawn to match. The cells say the same, so the page is the same, and formulas are
unchanged. A table inside a quote or a list is left as written. Pressing it again changes nothing in a table that is
already lined up.

**Symbols.** In every `<script>` of the note, plain words
become their symbols, or the reverse:

| Word     | Symbol |
| -------- | ------ |
| `lambda` | `λ`    |
| `->`     | `→`    |
| `<=`     | `≤`    |
| `>=`     | `≥`    |
| `!=`     | `≠`    |
| `sqrt`   | `√`    |

- If any code in the scripts still has a plain word, every one becomes its symbol. When none is left, every symbol goes back to its word. Pressing it twice gives back what was written, except that the tables stay lined up.
- Only script code changes: prose, strings, comments, characters, and scripts shown in `<code>` or backticks are left alone. Whole words only: `string->symbol` is not touched.
- Any other key between the two presses cancels it.
- Each line that changes is its own small edit, so the cursor and undo history stay where they were.
- A script means the same either way: the reader takes symbols as the words they stand for.

## Also

| Keys                                                                                                                                                     | Where                                   | Does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| -------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `:`                                                                                                                                                      | view                                    | open a command line: `:w` (save), `:w "Title"` (save under that title: a note that has another is renamed, and links to it follow), `:sp`, `:vsp` and `:only` (see *Two panes*), `:c` / `:close`, `:saveas`, `:lock`, `:q` / `:quit` (log out, then quit: see *Closing and quitting*), `:backups` (the copies kept of your vaults, see *Vaults* in [How to use notes](How%20to%20use%20notes.md)), `:restore-initial-notes` (puts the notes that ship with the app back as shipped, deleted or edited), `:restore name` (just one of them: `:restore settings`, `:restore folio-night`, `:restore Folio Night`), `:open Title`, `:e Title` / `:edit Title` (that note in the editor, or a new one of that title), `:journal [date]`, `:news` (see *News* in [How to read feeds](How%20to%20read%20feeds.md)), `:repl` (a new REPL, see [How to use the REPL](How%20to%20use%20the%20REPL.md)), `:wysiwyg` (see [How WYSIWYG mode works](How%20WYSIWYG%20mode%20works.md)), `:mcp [on\|off\|rw\|ro]` |
| `:w`, `:w "Title"`, `:sp`, `:vsp`, `:only`, `:saveas`, `:lock`, `:q`, `:backups`, `:open Title`, `:e Title`, `:journal [date]`, `:mcp [on\|off\|rw\|ro]` | editor (Vim)                            | the same commands                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Esc                                                                                                                                                      | command line                            | close it                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| Cmd+N                                                                                                                                                    | anywhere                                | new note, in the editor, cursor on the title                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| Cmd+S                                                                                                                                                    | anywhere                                | scratch vault: save it with a passphrase; saved vault: save the note                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| Cmd+Backspace                                                                                                                                            | anywhere                                | delete the note on show, after a confirmation (File ▸ Delete Note…). Cmd+Backspace no longer deletes to the start of a line in the editor or a text field, since the menu takes the key                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Cmd+Shift+Backspace                                                                                                                                      | anywhere                                | delete the open vault, after a confirmation (File ▸ Delete Vault…)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| Cmd+B, Cmd+I, Cmd+U                                                                                                                                      | editor                                  | bold, italic, underline the selection (again to take it off)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| Cmd+Shift+Enter                                                                                                                                          | editor                                  | the model writes the next sentence at the cursor, and waits; again for the one after it. See *Let the model write on* in [How WYSIWYG mode works](How%20WYSIWYG%20mode%20works.md)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| Cmd+Shift+D                                                                                                                                              | a note edited as its page, a chat's box | write down what you say, and stop. See *Speaking instead of typing* in [How to use notes](How%20to%20use%20notes.md)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| Cmd+Shift+I                                                                                                                                              | view, editor                            | the note as the plain Rana text it is written in, and back to its page: the `</>` beside the lock                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |

## Deleting

Both ask first, in a dialog where Cancel has the focus, so a stray Enter does nothing. Esc and Cancel say no.

- **Delete Note.** The note, its tags, fields and links go. Links to it from other notes stay as written and dangle, and settle again if a note takes its title. Pages whose scripts looked it up or queried for it are brought up to date. Then a blank note is shown. A note that was never saved is only discarded. A built-in note, such as the guide, is not brought back. There is no undo.
- **Delete Vault.** A scratch vault is dropped. A saved vault is closed, its file and SQLite's `-wal`, `-shm` and `-journal` files beside it are deleted, and it is taken off the list; then you are back at the start. There is no copy and no undo. Only the vault that is open can be deleted this way.

## Closing and quitting

Quitting is two steps. The window's close button, Cmd+W, Quit (Cmd+Q, or from the Dock) and `:q` / `:quit` all do the same (but `:q` with two panes only closes one):

- **With a vault open, you are logged out.** Every vault tab with a vault open is closed, as `:lock` closes one: the note on show is saved first, and you are at the login screen. A scratch vault with notes asks first, since they are only in memory: Cancel keeps it open, and stops there (`:saveas` keeps it). An empty scratch vault goes without asking.
- **At the login screen, Coqui quits.** With Quick Capture kept running (the double-Option gesture or ⌥C), the close button only hides the window; Quit still quits.

## Quick Capture

| Keys            | Where                       | Does                                                                     |
| --------------- | --------------------------- | ------------------------------------------------------------------------ |
| Cmd+Shift+Space | Coqui                       | Open Quick Capture                                                       |
| Option, Option  | Outside Coqui, when enabled | Open or focus Quick Capture (macOS Input Monitoring may be required)     |
| Cmd+Enter       | Capture                     | Save the draft once and dismiss after success                            |
| Cmd+Esc         | Capture                     | Hide and keep the draft                                                  |
| Esc, Esc        | Capture editor              | Switch to Preview without saving; the first Esc retains its Vim behavior |

Capture uses the normal multiline editor: Return inserts a newline in insert mode. Its Preview/Edit button switches
between the existing editor and renderer. Inside Coqui's editors, Option, Option continues to format the note.
