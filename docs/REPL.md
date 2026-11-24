# The REPL

A REPL is a note you type into. What you type is run, and what it gave is added to the note, so the note is the log of the
session, as a terminal's scrollback is. `:repl` makes one from the template `@:/template/repl`; it is a note like any other,
kept in the vault, found in the sidebar under **REPL**, and still there when you come back.

```
6
9001
```

## The page

The text of the note is the log, read as Rana: what each input gave, and nothing else. The prompt and what you typed are not
copied into it. A value is a block of its own that shows it as it is (Rana's `<code>` block, whose body is verbatim), so a
`*` or `[[` in a string stays as it is, and a `</code>` in a value is shown, not obeyed. The page draws it as a terminal does: one monospace page, the prompt on the line after the last answer, and a click anywhere on the
page puts you in the input. A long line wraps at the edge, at a space where there is one and inside a word where there is
not; a long input wraps in the box, which grows to show all of it, with its continuation lines under the start of the input.

| Key | Does |
|---|---|
| Enter | run the input |
| Shift+Enter | start another line |
| Up, Down | the previous and next input, from the first or last line of the box |
| Alt+P, Alt+N | the same, from anywhere in the box |

If an input does not run, the reason is shown in a small box above the prompt, and the input stays where it is to be edited.
Nothing is added to the log, written or kept.

## What an input is

An input is tried in this order:

1. **Scheme** (Steel, in the Rana dialect, the same as in a note's scripts). The value is added: a string as its text
   without quotes, a number or a list as Steel writes it, a field as it is. An input that gives nothing (a `define`, a
   write) adds nothing. A page (`(h1 "Report")`) is written as Rana, and the page draws it with its formatting.
   **What the input prints** (`display`, `displayln`, `write`, `print`, `println`, `write-string`, `write-char`,
   `newline`) is logged first, as one verbatim block of its own, then the value in another:
   `(begin (display "a") (newline) (display "b") 42)` logs a block holding `a` and `b`, then a block holding `42`.
   `display` shows a string as it is and `write` and `print` with its quotes; a trailing newline is dropped; a port
   argument is ignored. A prelude's printing is not the input's and is not logged. Past 1 MB the rest is dropped and the block
   says so. If the input fails, what it had printed goes with it. Nothing a script prints reaches the app's console.
2. **Rana**, if it is not Scheme and does not open like code (`(`, `[`, `'` or a backtick). It is the answer: it is added to
   the log as you wrote it, and the page draws it: `**bold** and [[a link]]` is bold, with a link. If the Rana is malformed too, that is the
   error.
3. **An error.** An input that opens like code and fails is an error in code, never prose: `(lenght x)` says so. Prose
   that has to open with a bracket or a quote is written with a backslash before it: `\(lenght x\)` is the text
   `(lenght x)`. A backslash before an opening bracket or quote means prose; the backslash before `(` and `)` inside it is
   taken off.

A name that is defined is its value, so `dose` is the number when the note has a field `dose`, and the word otherwise.

## The environment

The fields of the note are its environment.

| Field | Is |
|---|---|
| `prompt` | what is printed before an input: text as it is, or Scheme if it starts with `(`, run each time (`now` is the time, and the note's fields are there). With none, `rana> ` |
| `prelude` | Scheme run before every input. A name it defines is there in every input |
| any other field of your own | a variable of that name: `dose` for a field `dose`. A number or a boolean keeps its type, anything else is text. A field that is not a Scheme name, or starts with `coqui:`, is not bound |

Also there: `now` (the time, as text `format :time` takes), `*self*` (the REPL note), and `*last-note*` (the note that was open
before the REPL, or `#f`).

Each input runs on an engine of its own, so the only state kept between inputs is the prelude. A `define`, `def`, `struct`
or `require` that works is added to it, one definition for each name, the newest last, so a name can be defined again.
A prelude that does not run is named as the problem instead of being mistaken for prose.

### Libraries

A note of type **Scheme** is a library. `(require "@:/lib/units")` loads it by title, as if it were a file; it brings in the
names the note `provide`s. Put the `require` in `prelude` and it is there for every input. See [SCRIPTS.md](SCRIPTS.md).

## Showing

`(display :toast "Hello, world!")` shows the text briefly at the pointer, as a small box that a click puts away. It is
not logged. `(display :toast "Hello, world!" :x 100 :y 300)` puts it there instead: `:x` and `:y` are pixels from the top
left of the window, and are given together. A toast is always kept inside the window. Before the pointer has moved it is
in the middle of the window.

This is the first of Coqui's events (see `src-tauri/src/events.rs`): the script asks, once the input has run, and the page
shows it. Only a REPL's input does: a page's script, and a prelude, are drawn without showing anything. A `display` whose
first argument is not a keyword prints as before. A keyword other than `:toast`, a toast with no text, and a half-given
place are errors that say so.

`(modeline-toast "Saved **twice**" :duration 2.5)` puts a short message in the modeline, after the note's name and before the
word count. The text is read as inline markup (`**bold**`, `_italic_`, `__underline__`, `~strike~`, `` `code` ``) and is cut to
100 characters. `:duration` is seconds (a fraction is fine); without it the message stays about 4 seconds, and `:duration 0`
keeps it until the next message. Like `display :toast`, only a REPL's input shows one. No text, a negative or non-number
`:duration`, and any other keyword are errors that say so.

## Reading

The `note:` functions read a note. Each takes the note first, as a note or a title in quotes, and reads the note in
scope (the REPL note itself) when it is left out. A field is named by a keyword.

| Call | Gives |
|---|---|
| `(note:read [note] :power-level)` | the field's value, or `#f` when the field or the note is not there |
| `(note:field-exists? [note] :power-level)` | the same: the value, which counts as true whenever the field is there (an empty field is `""`), or `#f` |
| `(note:links [note])` | the titles it links to, computed links included |
| `(note:backlinks [note])` | the titles that link to it |
| `(note:tag-exists? [note] tag)` | whether it has the tag |
| `(note:exists? note)` | whether there is such a note |
| `(note:age [note])` | seconds since it was made |
| `(param :servings)` | what `{{Note\|servings=4}}` gave the note this is in, as text, or `#f` |

What every note has is read the same way: `:id`, `:title`, `:content` (what the page shows), `:content-type`,
`:created`, `:modified`, `:tags`, `:links` and `:backlinks`. A field holding a number is a number, so
`(equal? (note:read "Vegeta" :power-level) 9001)` tests a value.

`(note-field "Title" :x)`, `(note-query :tag "x")`, `note-title`, `note-tags` and the rest of the functions of a note's
scripts are there too, and the `coqui:` readers they replace (`coqui:read`, `coqui:read-field`, `coqui:note-exists?`,
`coqui:field-exists?`, `coqui:tag-exists?`, `coqui:note-tags`, `coqui:note-links`, `coqui:note-backlinks`,
`coqui:note-age`) still work. A REPL sees every note.

## Writing

Only a REPL (and the tools a chat's scripts define) can write. The data comes first, and the note and the field are keywords.

| Call | Does |
|---|---|
| `(coqui:write "text")` | replace the text of the note |
| `(coqui:append "text")` | add to the end of the note's text |
| `(coqui:write-field 5 :book.dose)` | set a field (one value for each field name) |
| `(coqui:rename-field :book.dose :book.mg)` | give a field of your own another name, keeping its value |
| `(coqui:make-note "text" ...)` | make a note, and give its title (see below) |

Each takes `:note` for another note: `(coqui:write "text" :note "Gohan")`. **Left out, the note is the REPL note itself**,
so `(coqui:write "x")` replaces the log: name the note you mean. A field is named by a keyword, a string or a quoted symbol:
`:book.dose`, `"book.dose"`, `'book.dose`. A field keeps its type: `5` is a number, `#t` a boolean, and the string `"5"`
stays text. Because the data is first, a partial application reads either way:

```
(def write-to-gohan %(coqui:write _ :note "Gohan"))
(write-to-gohan "Goku is gone again.")
```

- **A write is applied when the input has run**, in one transaction with the input's others: all of it or none. If one is
  wrong, none is applied, and the input is an error.
- **There is no undo.** What the input wrote is in the log, and the notes are as it left them. A write to
  `coqui:permissions` is applied like any other.
- Not written: the field `title` (a rename rewrites links in other notes), `created` and the other built-in properties; a field
  that is not your own cannot be renamed (`coqui:` fields are the app's); an image note cannot be written to.
- A write and a read of the same note in one input do not see each other: the read is of the note as it was.
- At most 10,000 writes and 10 MB of text in one input.

### Making a note

```
(coqui:make-note "Versions of the forest"
  :title "The forest of ages"
  :tags '(:forest :ages)
  :power 9001)
```

The text comes first, then keywords. `:title`, `:tags`, `:type` and `:from` are the call's own; **any other keyword is a field**, typed
as in `coqui:write-field` (`9001` a number, `"04462"` text that stays text). The call gives back the note's **title**, so it
is in the log, and a later write in the same input can name the note by it:
`(coqui:append "more" :note (coqui:make-note "text" :title "T"))`.

| Keyword | Is |
|---|---|
| `:title "T"` | the title. With none, or an empty one, the note is called `Note`, then `Note/1`, `Note/2`, ... the first free (counting what this input has already made). A title you give that is taken is an error at once, not a new number |
| `:tags '(:a :b)` | tags, as keywords or strings (a tag is the title of a note); one alone, `:tags :a`, will do |
| `:type "plain"` | the type, by the name the editor shows (`"scheme"`, `"markdown"`, ...); Rana if left out. An image note cannot be made this way |
| `:from "@:/template/event"` | start from a template: its text, tags and fields come first, and what the call gives goes over them (an empty text keeps the template's). The template's own bookkeeping (`coqui:creates`, `label` and the `template` tag) stays behind. `{name}` places in the template are left as written, so give the fields you need: `:scheduled "2026-11-20"` |

The note is made when the input has finished, with the input's other writes: if anything fails, no note is made. As with every
write, a read in the same input does not see it.

## Chats

`(chat "How do I create a note?")` makes a chat note, as `:chat` does (a clone of `@:/template/chat`), starts the model on
your prompt in the background, and gives back a **handle**. The model's whole answer, with its thinking and tool calls, is in
the chat note as usual. The handle is not logged. What is logged is your question, as a quote (`> How do I create a note?`,
the way a chat note holds it). A line stays right under it, above the prompt, while the chat goes on
(`chat "Chat 2026-11-17-09:14": thinking…`, then `answering…`). **When the chat answers, that line goes and the answer is
added to the log as Rana** under the question, as if the input that asked for it had returned it, with the prompt below. So
it reads: the question, how it is going, then the answer, then the prompt. Anything you were typing stays in the box.
If the chat fails, the line becomes the reason, and no answer is added. (The answer reaches the log even if you have gone
to another note: it is there when you come back.)

| Call | Does |
|---|---|
| `(chat "prompt" ...)` | ask in this REPL's chat and start it; gives a handle. The first time, a chat is made; after that the same one is used, so the conversation goes on (see below). `:new-note #t` starts another chat, and `:new-note "Title"` starts one with that title. `:max-tokens`, `:context-window`, `:system-prompt` and `:model` set a **new** chat note's fields instead of the template's. `:note "Title"` asks in a chat that exists, whoever made it, and then the settings are the note's own. `:thinking #f` makes the model answer without thinking for **this question only**, and `:thinking #t` makes it think; it works on a chat that exists too, and changes nothing in the note |
| `(get h)` | the answer, once there is one (a string: Rana, without the thinking), and before that a status symbol, below |
| `(why h)` or `(why? h)` | the reason a chat failed, as text |
| `(cancel h)` | stop a chat that has not finished; `#true` if there was one to stop |
| `(thinking? h)`, `(responding? h)` | the same as `(eq? (get h) 'model-thinking)` and `'model-responding` |

`*last-chat*` is the handle of the last chat this REPL started, so `(get *last-chat*)` needs no `define`.

**The REPL's chat.** A chat the REPL makes carries a field `repl.owner` holding the id of that REPL (a field of your own, not
an official one: the app only reads it). The next `(chat ...)` from the same REPL asks in the newest chat that has it, so the
model remembers the earlier questions, and the notice says `(same conversation)`. Another REPL has a chat of its own.
- **A new conversation:** `(chat "..." :new-note #t)`. The new chat becomes the one the next question goes to.
- **Settings only for a new chat.** `(chat "..." :max-tokens 64)` when the REPL already has a chat is an error that says to
  add `:new-note`. Change a chat's settings by editing its note.
- **When it is nearly full** (the note holds about 70% of `context-window`, at three characters to a token), the next
  question starts a new chat instead and says so, since the model would soon not fit the history, and each turn reads all of it.
- A chat you delete is made again. The `repl.owner` field can be removed from a chat to leave it for good.

What `(get h)` says before there is an answer is a symbol, so it is never mistaken for one:

| Symbol | Means |
|---|---|
| `model-queued` | waiting for the model, which another chat is using (one chat runs at a time) |
| `model-thinking` | the model is thinking |
| `model-responding` | the model is writing its answer |
| `model-not-found` | the model (or its projector) is not where the chat says it is; `(why h)` says which |
| `model-error` | it failed; `(why h)` says how |
| `model-cancelled` | it was cancelled |

A status from `get` is shown above the prompt for a few seconds and not added to the log, so asking again and again leaves
nothing behind. The answer from `get` is an ordinary value: a string, so it is logged as it is, in a block (the answer
that arrives by itself, above, is written as Rana instead). To have `get`'s answer drawn as Rana, say so with `(rana text)`,
which reads Rana source into a page: `(rana (get *last-chat*))`. Asking for an answer that was already added to the log
adds it again.

- **A chat starts when its input has finished.** Asking for it in the same input is an error; ask in the next one.
- **A definition that starts a chat is not kept.** `(define h (chat "..."))` is used for its input and left out of the
  prelude, which runs before every input and would start the chat again each time. The REPL says so. The same goes for a
  definition that writes.
- **No one can approve a write** from a chat started here, so a write the model asks for is refused at once.
- **Cancel** stops the model at its next token. A chat that was still queued never starts.
- A chat lives until the app closes: after a restart a handle is unknown, though the chat note is still there.

**Thinking.** A chat note has a field `thinking`, `on` or `off` (none is `on`), and so does the chat template, which sets it for
every new chat. It is the default; `:thinking` over it, for one question, wins. A model that is told not to think goes
straight to its answer, which is much quicker and usually less careful. It is the template variable `enable_thinking` that
carries it, so it works with a model whose template reads it (the Qwen3 family does).

**Watching it work.** While the model thinks and answers, what it has given so far is written into the chat note about once a
second, so opening the chat shows the thinking as it comes (a `<thought>` block, then the reply). A chat page that has the
note open shows it live, and keeps what you are typing in its box. When the turn is over the answer replaces what was written. If
you cancel, or the turn fails, what had been written stays in the note, cut off.

## Limits

- An input runs for at most two seconds, in the same sandbox as a note's scripts: no files, no processes, no network.
- The log is kept to 10 MB; past that the oldest entries are dropped.
- App commands (`:open` and the rest) are not available from a REPL.
