# The RANA prompt

> The command panel (`~`, Ctrl+`, `:panel`) and the **Merge** preview (`REPL-OUTPUT`, `:merge`) are tabled for now; the scratch
> note `@:/tmp/repl` stays. What follows describes the prompt as it was, and is not reachable from the UI at present.

The prompt: what you type is Scheme (Steel, in the RANA dialect), run
with the note on screen as `*self*` (or the empty `@:/tmp/repl` when none is), and the answer is the value Steel sees.
Each input has an engine of its own: a name defined in one input is not there in the next.

## Reading

`(coqui:read-field :dose)` is what `(field :dose)` is short for, and `(coqui:read)` is the text of the note. Both take
`:note` (a note, or a title in quotes) and read this note when it is left out: `(field :dose :note "Gohan")`. The prompt
reads its own drafts (below); a page never does.

## Writing

The data comes first, and the note and the field are keywords.

| Call | Does |
|---|---|
| `(coqui:write "text")` | replace the text of this note |
| `(coqui:append "text")` | add to the end of this note's text |
| `(coqui:write-field 5 :book.dose)` | set a field of this note (one value for each field name) |
| `(coqui:clear-note "@:/tmp/repl")` | empty the scratch note (only that note) |
| `(coqui:rename-field :book.dose :book.mg)` | give a field of your own another name, keeping its value |

Each takes `:note` for another note: `(coqui:write "text" :note "Gohan")`. A field is named by a keyword, a string or a
quoted symbol: `:book.dose`, `"book.dose"`, `'book.dose`. `(coqui:write x)` is `(coqui:write-field x :content)`. Because the data is first, a partial application reads either way:

```
(def write-blah %(coqui:write "blah" :note _))
(write-blah "Gohan")
(def write-to-gohan %(coqui:write _ :note "Gohan"))
(write-to-gohan "Goku is gone again.")
```

Left out, the note is the one on screen: the note you are looking at, or the scratch note `@:/tmp/repl`. Text is written
as given, anything else as the prompt prints it. A field keeps its type: `5` is a number, `#t` a boolean, and the string
`"5"` stays text. A note in the vault must not be an image. Writing the field `:title` is refused for now (a rename rewrites links in
other notes, which `undo` could not put back exactly), as are `created` and the other built-in properties. `rename-field` works only on fields of your own: not a built-in property, and not a `coqui:` field, which the app relies on.

**The note on screen when it is not in the vault** (the scratch note, or a note not saved yet) can be written to too. It
is never put in the vault: `:w` puts what you wrote in its editor. If its text or fields are not what they were when the
prompt first wrote to it, `:w` refuses and says so, so what you typed is not overwritten. That part of a `:w` is not
undone by `undo`, nor kept in the log.

**A write changes nothing yet.** It is queued, and the prompt reads it back at once. `:w` (or
`(coqui:command "write")`) applies everything queued, in order, in one transaction: all of it or none. It stops, and
says which note, if a note changed after the prompt first wrote to it, so nothing is overwritten. A change to
`coqui:permissions` is shown and asked about first.

- An input is queued whole or not at all: if one write in it is wrong, none of its writes are queued.
- `discard` (as `(coqui:command "discard")`) drops what is pending. Locking the vault or quitting does too.
- `undo` puts back what the last `:w` changed, one `:w` at a time, as long as the notes have not been changed since. The
  vault keeps the notes as they were for 10 MB of history; a `:w` that could not be undone is refused.
- At most 10,000 writes and 10 MB of text can be pending.
- With the note being edited among the pending writes, `:w` asks you to leave the editor first.

Only the prompt can write. A note's own scripts have the read functions only.

Every applied `:w` is kept in the vault (`event_batch`, `event_log`): what was written, to which note, when. The newest 1,000
are kept.

## The scratch note

`@:/tmp/repl` is held for as long as the vault is open and is never in it: not in the sidebar, a query, a search or MCP. It
is what you see when no note is open, and what you type in it is kept when you open another note (`:c`, `:close` or
`(coqui:close)` saves the note on show and goes back to it). Locking the vault, or quitting, discards it. Give it a title of its own and save
it, and a new note is made from it and the scratch note is emptied.

**What the prompt answers goes to the scratch note.** `(+ 1 2 3)` prints `=> 6` in the prompt's log, and `6` is put at the end of
the scratch note, each answer a paragraph of its own.

- **A page** (a node such as `(h1 "hi")`, or a list of them) is written as note text: the marks of a note where it has them
  (`# hi`, `* a` lists, `> quotes`, `**bold**`, pipe tables, `[[links]]`), and HTML's tags where it has not
  (`(div "hi" :class "x")` is `<div class="x">hi</div>`). The text is read back with the note's own parser and must give the
  same page. A page that cannot be written shows `#<node: why>` in the log and adds nothing to the note.
- **A string** is its text, without quotes. In the scratch note it is written so that it stays text whatever is in it:
  `*`, `<`, `[[` and the rest are escaped, so an answer can never become a tag, a link or a script in a note.
- **Anything else** (a number, a list) is as Steel writes it, escaped the same way in the note.
- An input that gives nothing, or that fails, adds nothing, and a scratch note over 10 MB takes no more.

With the prompt open and the scratch note not empty, it is shown at the end of the note on show, under a dashed rule with
`REPL-OUTPUT` in it. The rule and what is under it are drawn, not saved: they are not part of the note's text. **Merge** on
the rule, `:merge`, or `:w` while the rule is showing removes the rule and appends what was under it to the note, as paragraphs
after the note's own text, and empties the scratch note (text and fields), in one `:w`. In the scratch note itself `:w` does
nothing: it is not saved, it just exists.

The merge is a write like any other: it is queued, applied by `:w`, and undone by `undo`. `(coqui:concatenate-notes n1 n2 ...)`, which it
need not use, gives the notes' texts as one string, in order, with a newline between them unless one
already ends in a line. It writes nothing and leaves the notes alone. `coqui:clear-note` works on the scratch note only. Writes
to the scratch note are drafts like any other, and `:w` refuses if what is in it was changed after the prompt first wrote to
it. `undo` of a `:w` that emptied it fills it again. The report of a `:w` gives each note's size before and after, so a large
change to a note stands out.

## Asking about notes

These work in the prompt and in a page, and all take the note as a title in quotes or a note (this note when left out, where
it says so):

| Call | Gives |
|---|---|
| `(coqui:note-exists? note)` | whether the note exists |
| `(coqui:field-exists? field :note n)` | whether it has the field (a built-in property always counts) |
| `(coqui:tag-exists? tag :note n)` | whether it has the tag |
| `(coqui:note-tags [note])` | its tags |
| `(coqui:note-links [note])` | the titles it links to, computed links included |
| `(coqui:note-backlinks [note])` | the titles that link to it |
| `(coqui:note-age [note])` | seconds since it was made |

The prompt and your pages see every note. Code run for a narrower audience (a chat, an MCP client; none runs scripts yet)
sees only the notes whose `coqui:permissions` names that audience, and to it the others do not exist: `note-exists?` is
`#false` for one it may not see, exactly as for a title that is not there, and no link, backlink, tag or query names one.
Because a tag is the title of a note, a tag shows only when its note may be seen. A link to a title with no note is left out too:
if it were shown, a hidden note's link being left out would tell that audience the note exists. Links are as saved: a note
you have written to and not applied shows its old links.

## Commands

`(coqui:command "open" "Gohan")` runs what `:open Gohan` does; each command takes the arguments it needs and ignores the
rest. They run in order after the input has finished. `close` (also `:c`) closes the note on show and goes back to the scratch note.
