# How to use scripts

A note can compute. A `<script>` runs a small program when the page is shown, and the page
shows what it gives back: a list of other notes, a table, a total, a date written your way.
The language is Scheme (the [Steel](https://github.com/mattwparas/steel) engine) with a few
conveniences. See [How to use notes](How%20to%20use%20notes.md) for the basics of notes and [How to use tags](How%20to%20use%20tags.md) for your
own tags and styles.

## Your first script

```coqui
<script>
(* 6 7)
</script>
```

The page shows `42`, not the script. The last value of the script is what appears:

- **Text and numbers** show as text.
- **Nodes** (built with `ul`, `table`, `link` and the rest, below) show as a page.
- **A list** of nodes shows as all of them.
- **Nothing** shows nothing, so a script that only defines things leaves no trace.

A script is a **block**: its output stands on its own, and a script in the middle of a line
splits the paragraph. Nodes appear exactly as built, with nothing wrapped around them; text
appears in a monospace block. Write `<script inline>` to put the result inside a sentence
instead (text becomes a plain span). If an inline script makes a list or a table, which
cannot sit in a sentence, the paragraph is split there.

If a script fails, the error shows in its place with the reason, and the rest of the note
still shows.

## How scripts run

- A script runs each time the page is built, so what it shows is always current.
- **Safe by design.** A script cannot read files, start programs, use the network or touch the app's window. It only sees your notes, through the functions below.
- **Drawing never acts.** A page's script, a prelude, a sidebar list and a thumbnail may read the browser (`chromium:read-site`, `chromium:links`) but not act on it or import from it: `chromium:click-link!`, `chromium:scroll-window!`, `chromium:with-mouse-motion`, `:tab`, `chromium:select-image` and `chromium:screenshot` give an error there. They work in a REPL's input, in a chat's `@(...)`, and in a tool. A REPL definition that acts is run once and is not kept in the prelude.
- **Two seconds.** A script that runs longer is stopped and shows an error; so do the note's later scripts, since they share its engine.
- **Scripts in one note share their definitions.** A `(def x 3)` in one script is there in the scripts after it. Another note has its own: an included note's definitions are its own.
- A script can build at most 50,000 nodes, so a loop cannot fill memory.

## Sharing code between notes

A note of type **Scheme** is a library. `(require "@:/lib/units")` loads it by title, as if the note were a file (no file is
ever read), and brings in the names it `provide`s:

```
; the note @:/lib/units, type Scheme
(provide mg->g)
(define (mg->g x) (/ x 1000))
```

A name the library does not `provide` stays inside it. Requiring a note that is not a Scheme note, or a title that does not
exist, is an error that says so; a path such as `/etc/passwd` is the same error, not a file. A script that uses `require`
gets an engine of its own. The note is read as the script's audience may read it. Global script declarations cannot
`require` yet.

### Tags and styles from a library

A library can give tags and styles as well as functions, so the code lives in one note and the prose in another. A
`def` with a template, a `def-xml` or a `def-css` whose name the library `provide`s is a tag, or a style rule, of every note
that requires it:

```
; the note nursing-413-widgets, type Scheme
(provide spo2 aox)
(def (spo2 v) @{**${v}**})
(def (aox [place #f] [person #f] [time #f]) @{oriented to ${(if place "place " "")}${(if person "person " "")}${(if time "time" "")}})
```

```
# Nursing and Ethics
A patient with <spo2 v="93"/>, <aox place person time="false"/>, needs further assessment.

@(require "nursing-413-widgets")
```

- **Anywhere in the note.** `@(require "Title")` can stand on any line. It runs before anything else on the page, so a tag above it, and a call before it, use what it gives.
- **The title is written out.** `@(require (string-append ...))` is not looked up ahead: what a note uses is there to read.
- **What it does not `provide` stays in it**, tags and styles too.
- **One tag, one library.** Two libraries that give the same tag are an error at the second `require`, naming both.
- **`true` and `false`.** A tag's attributes are text. Where a parameter's default is `#t` or `#f`, `"true"` and `"false"` are booleans, and an attribute written bare (`place`) is true.
- A tag's name is lowercase letters, digits and `-`: `<aox>`, not `<AOx>`.

## The language

Scheme writes a call as `(function argument ...)`: `(+ 1 2)` is 3. A few things are enough to
start:

```
(def x 3)                      ; a value. Everything after ; is a comment
(def (square n) (* n n))       ; a function
(square x)                     ; 9
(if (> x 2) "big" "small")
(map square (list 1 2 3))      ; (1 4 9)
(filter %(> _ 1) (list 1 2 3)) ; (2 3)
(let ([a 2] [b 5]) (* a b))
```

Available as usual: `+ - * /`, `max`, `abs`, `round`, `expt`, comparisons, `and or not`,
`cond`, `when`, `unless`, `let`, `lambda`, lists (`list`, `length`, `append`, `reverse`,
`first`, `second`, `take`, `drop`, `list-ref`, `sort`, `repeat`, `cycle`, `contains`, `any`), higher-order functions (`map`, `filter`,
`foldl`, `apply`, `range`), and strings (`string-append`, `string-join`, `substring`,
`string-length`, `string-upcase`, `number->string`, `string->number`).

`(take lst n)` and `(drop lst n)` keep or leave out the first `n` items, and a list shorter than `n` is not an
error. `(repeat x n)` is a list of `n` copies of `x`, and `(cycle lst n)` is `n` items of `lst` going round and round, so
`(string-join (repeat "| | |" 3) "\n")` is three rows. `n` is a whole number from 0 to 10000 for these two. `(contains lst x)`
is whether `x` is in the list (compared as `equal?` does), and `(any pred lst)` is whether `pred` is true of any item.

Coqui adds a few spellings:

| Write                                    | Means                                                                 |
| ---------------------------------------- | --------------------------------------------------------------------- |
| `:name`                                  | a keyword, a name that stands for itself: `:title`, `:year`           |
| `%(+ _ 1)`                               | a short function of one argument, `_`. Same as `(lambda (_) (+ _ 1))` |
| `(def ...)`                              | `define`: `(def x 3)` and `(def (f x) ...)`                           |
| `lambda`, `->`, `<=`, `>=`, `!=`, `sqrt` | may be typed as `λ`, `→`, `≤`, `≥`, `≠`, `√` and mean the same        |

Press **Alt twice** in the editor to turn every one of those words in your scripts into its
symbol, or back again. A list of keywords needs a quote: `'(:title :created)`; without it
Scheme reads it as a call.

## Reading notes

`*self*` is the note the script is in. Wherever a note is asked for, its title will do: `(note-title "Vegeta")`.

| Write                                                                           | Gives                                                                                                                                                                             |
| ------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `(note-get "Vegeta")`                                                           | the note with exactly that title, or `#f` if there is none                                                                                                                        |
| `(note-search "saiyan prince")`                                                 | the notes with every word in the title, the text or a tag, as TiddlyWiki searches. After the words come `note-query`'s conditions: `(note-search "prince" :tag "anime" :limit 5)` |
| `(note-title)`                                                                  | the title of this note. With a note, `(note-title n)` is that note's                                                                                                              |
| `note-content`, `note-content-type`, `note-id`, `note-created`, `note-modified` | the same way                                                                                                                                                                      |
| `(note-tags)`                                                                   | the tags, as a list                                                                                                                                                               |
| `(note-field n :dose)`                                                          | a field of a note, or `#f` if it has none (or there is no such note)                                                                                                              |
| `(note-field n)`                                                                | its content, as markup that `render` reads as that note                                                                                                                           |

Fields keep their kind: a number is a number, true or false is a boolean, several values are
a list, and a date or time is a **time-span** with a start and an end (`(time-span-start v)`,
`(time-span-end v)`). A property such as `:title` or `:created` is text. Times are stored in
UTC.

```coqui
<script>
(string-append "This note is called " (note-title) ".")
</script>
```

## Showing notes: `view`, `note`, `field` and `render`

These put a note, or a field of one, on the page, as `<view>` does:

| Write                                       | Is                                                                                                                        |
| ------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `(view :note "Vegeta")`                     | `<view note="Vegeta"/>`                                                                                                   |
| `(view :field 'power-level)`                | `<view field="power-level"/>`, of this note                                                                               |
| `(view :note "Vegeta" :field 'power-level)` | `<view note="Vegeta" field="power-level"/>`                                                                               |
| `(view :note "Vegeta" (h1 "Gone!"))`        | `<view note="Vegeta"><h1>Gone!</h1></view>`: the rest is the fallback                                                     |
| `(note "Vegeta" ...)`                       | `(view :note "Vegeta" ...)`, and `(render (note-field "Vegeta"))`                                                         |
| `(field 'power-level ...)`                  | `(view :field 'power-level ...)`                                                                                          |
| `(field 'power-level "Vegeta" ...)`         | `(view :note "Vegeta" :field 'power-level ...)`, when there is a note of that title; any other text there is the fallback |
| `(render "**text**")`                       | the markup made into page, its scripts run and its views shown                                                            |

A field is named in quotes, as a keyword or as a quoted symbol: `"power-level"`, `:power-level`, `'power-level`.
What every note has is named the same way: `(field :title)`, `:created`, `:modified`, `:type` (shown by its name, `Rana`) and
`:tags`. `field` puts a value on the page; to work with the value, read it: `(note-field "Vegeta" :type)` is
`"text/vnd.coqui"`, and `(length (note-tags))` is how many tags this note has.

In the text of a note, `@(...)` runs Scheme where it stands: `Power: @(field 'power-level)`. A tool made with
`def-tool` is called by its name, `@(weather :zip "04462")`.

In a chat, `@(...)` in your message or in the `system-prompt` field runs just before it is sent, and the model gets
what it gives as text: `@(note "Vegeta")` is the note's text as written, `@(note-field "Vegeta" 'power-level)` the
value, `@(weather :zip "04462")` the tool's answer. It sees only the notes the model may (see `coqui:permissions`).
`@(image "Vegeta")` and `@(audio "Clip")` give the model the picture or the sound, where the call stands, when its
model can take them; a model that cannot is told their names. `\@(` keeps an `@(` as text.

## Markup in Scheme: `@{...}`

`@{...}` is markup, written in Scheme. `${...}` in it is the value of an expression. A function made with `def` that has one
in its body is also a **tag** of the note:

```
(def (complaint badge title [description "Not said"]) @{
  : <badge>${badge}</badge> ${title}
  :: ${description}
})
```

All of these show the same:

```
<complaint badge="ADD" title="A new feature"/>
@(complaint :badge "ADD" :title "A new feature")
@(complaint "ADD" "A new feature")
```

- **Parameters** are given by name or in order. One with a default, `[description "Not said"]`, can be left out. A missing one, or a name it does not have, is an error where the tag or the call stands.
- **The body** of the tag, already read, is `${_}`.
- **Values are content.** Text in a value is never read as markup: a title holding `<b>` or `**` shows just that. A value can be text, a number, a node (`(em "x")`, another `@{...}`) or a list of these. `#f` shows nothing. In a tag's attribute, a `[[link]]` or a `{{transclusion}}` the value's text is used.
- **`@{...}` is a value**, so it goes anywhere: `(if x @{: a} @{b})`, `(map (lambda (x) @{_${x}_}) xs)`.
- **Inline or block.** One paragraph flows in a sentence. Anything more stands on its own.
- The indent that the lines share is dropped, and so are the first and last line when they are empty.
- Braces in the text come in pairs (`{{Note}}`, `$x_{1}$`); one alone is `\{` or `\}`, and `\${` is not an expression. An `@(...)` in the text runs on the page, where the parameters are not known, so use `${...}` for those.
- Links in the text are links of the note, and follow a rename.
- The tag comes from a `def` with named parameters at the top of a `<script>`, or of a library that `provide`s it (see *Tags and styles from a library*). Other forms, such as `(def (f . rest) @{...})`, are functions only. A name of a built-in tag is an error.

## Previews: thumbnails

While you type a call in the chat box or the note editor, it can show what it will give: its thumbnail. The app has one
for `note`, `note-field` and `image` (which draws the image after the call), and for the Chromium tools; a call
whose function has none is not previewed. They are part of the app (`THUMBNAILS` in `src-tauri/src/thumbnail.rs`), not
notes.

A thumbnail is given the call's own arguments, and what it gives is the preview; an error shows the call underlined,
with the message. The function called never runs while you type: only its thumbnail does, so a tool that goes out to
the network can preview as a label instead.

Nothing is worked out to make a preview: a thumbnail is given only arguments that are written out, text, numbers,
`#t`, keywords and quoted data. An argument that is a call or a name is shown as `<?>`, in bold and underlined, and the
thumbnail is not run: `@(image (note-field "Vegeta" 'portrait))` previews as **(image \<?>)**.

## Finding notes: `note-query`

`(note-query :tag "anime")` is a list of the notes that match. Each is a note you can read
as above. The conditions:

| Keyword                                 | Matches                                                                                                                                                                           |
| --------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `:tag "x"`                              | has the tag. Repeat it to need several                                                                                                                                            |
| `:title "x"`                            | the title contains the text, any case                                                                                                                                             |
| `:search "x y"`                         | every word starts a word in the title, the text, a tag or a field, in any order, any case and any accent: `soup` finds Soupy                                                      |
| `:field :name value`                    | the field holds exactly this text, number or true/false                                                                                                                           |
| `:above :name 3`, `:below :name 3`      | a number field above or below                                                                                                                                                     |
| `:has :name`                            | has the field                                                                                                                                                                     |
| `:type "chat"`                          | has that note type: its name in the editor (`chat`, `calendar`, `template`, ...) or its MIME type; `"image"` is every image                                                       |
| `:untagged`                             | has no tags                                                                                                                                                                       |
| `:system`, `:not-system`                | is, or is not, one of the notes the app ships (settings, themes, fonts, the sidebar). Only the app marks these, with the `coqui:system` field; a note of your own cannot carry it |
| `:linked-to "Title"`                    | links to that note                                                                                                                                                                |
| `:linked-from "Title"`                  | is linked from that note                                                                                                                                                          |
| `:sort :title`, `:modified`, `:created` | the order. `:title` by default                                                                                                                                                    |
| `:desc #t`                              | reverse it                                                                                                                                                                        |
| `:limit n`                              | at most n notes. 100 by default, never more than 1000                                                                                                                             |

A field name is a keyword or a string. `:field :year 1995` matches the number 1995, not the
text `"1995"`.

Put a list of notes first to look only at those, so queries chain:
`(note-query (note-query :tag "anime") :field :year 1995)`. `*all-notes*` means every
note, and is the default.

```coqui
<script>
(ul (map %(li (link (note-title _) :to (note-title _)))
         (note-query :tag "anime" :sort :title)))
</script>
```

## The sidebar: lists of notes

Each list in the sidebar's Notes panel is a note. Its script is a query, and the notes it finds are the list:

| Field        | Is                                                                                   |
| ------------ | ------------------------------------------------------------------------------------ |
| `coqui:kind` | `component`                                                                          |
| `component`  | `note-list`                                                                          |
| `locations`  | where it goes: `sidebar.notes.` and a name of your own, like `sidebar.notes.reading` |
| `label`      | the heading, if it is not the note's title                                           |
| `icon`       | a [Phosphor](https://phosphoricons.com) icon by name, like `book-open`               |

```scheme
(note-query :tag "reading")
```

A new list appears without anything else being changed. It comes after the lists the panel's note names in its `order`
field, ordered by name; adding its name to that field puts it where you like. A list whose script gives a page shows
the page. A list of your own at the same place as one the app ships is used in its place. Two of your own at one place
is a mistake, and the place says to keep one.

## Tables

(A table you write with pipes can also work out its own totals: see *Formulas in a table* in [How to use notes](How%20to%20use%20notes.md).)

`(notes->table notes :fields '(:title "Title" :created))` makes a table with a header and a
row per note. Each key is a property (`:title`, `:content`, `:created`, `:modified`, `:id`,
`:tags`, `:content-type`) or a field name, with an optional label in quotes. Without a label,
the key is Title-cased.

| Option                            | Does                                                                                                                             |
| --------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `:fields`                         | Required: the columns                                                                                                            |
| `:header #f`                      | no header row                                                                                                                    |
| `:empty-message "None yet."`      | shown instead of an empty table                                                                                                  |
| `:sort :year` or `'(:year :desc)` | the order of the rows. Numbers sort as numbers, text without case, times by start. A note without the field goes last            |
| `:on-cell f`                      | change a cell: `f` gets the row number, the column and the raw value (`#f` if the note lacks the field) and returns what to show |

```coqui
<script>
(notes->table (note-query :tag "anime")
              :fields '(:title "Title" :year :created "Added")
              :sort '(:year :desc)
              :on-cell (lambda (row col v)
                         (if (equal? col :created) (format :time "%-d %B %Y" v) v)))
</script>
```

An `:on-cell` that hands the value back, `(lambda (row col v) v)`, always works. A `#f` shows
as a blank cell, so to show a field that is `false`, return the text yourself.

## Formatting values: `format`

`(format :string "text" values ...)` fills in the text as `printf` does:

| Directive | Takes                                                        |
| --------- | ------------------------------------------------------------ |
| `%d`      | a whole number                                               |
| `%f`      | a number: 6 decimals, or `%.2f` for two                      |
| `%s`      | anything: text as itself, other values as Scheme writes them |
| `%%`      | a percent sign                                               |

Between the `%` and the letter you may put a flag (`-` to pad on the right, `0` to fill with
zeros, `+` or a space for a sign), a width and a precision: `%05d` gives `-0042`, `%8.3f`
gives `   3.142`, `%.2s` keeps two characters.

```coqui
<script>
(format :string "%d items, %.2f total, %s" 3 4.5 "ok")
</script>
```

Too few or too many values, `%d` with `2.5`, an unknown directive and a width over 1000 are
errors where the call is.

`(format :time "%A %-d %B %Y" v)` writes one time the way `strftime` does: `%Y %m %d %H %M %S`,
`%A %a` (day), `%B %b` (month), `%-d` (no leading zero), `%Z` (zone name). `v` is a time
field, or text such as `2026-11-09` or `2026-11-09T14:30:00Z`; a time field is written at its
start (`(time-span-end v)` writes the end). Add `:zone` after it: `"local"` (the default),
`"UTC"` or a name like `"Europe/Paris"`. A missing time (`#f`) gives blank text.
`(time-format v "…")` is the same with the time first.

## Building a page

A script builds a page with one function for each tag. Text, numbers, nodes and lists of
them are content, and a keyword with a value is an attribute:

```coqui
<script>
(div :class "box"
  (h3 "Doses")
  (ul (li "one") (li "two"))
  (a :href "https://example.org" "a web link"))
</script>
```

The functions: `h1` to `h6`, `p`, `div`, `span`, `section`, `article`, `ul`, `ol`, `li`,
`table`, `thead`, `tbody`, `tr`, `th`, `td`, `a`, `img`, `strong`, `em`, `code`, `pre`,
`blockquote`, `sub`, `sup`, `small`, `mark`, `del`, `ins`, `br`, `hr`, `details`, `summary`,
`figure`, `figcaption`, `link`, `image` and `audio`. Controls come from `<input>`, not from scripts.

- `(link "label" :to "Title")` is a link to a note, shown found or missing like a written one. With an `http`, `https` or `mailto` address it is a web link. The label defaults to the target.
- `(image "Title")` is the image kept in that note, as `<image note="Title"/>` writes it, and `(image :path "~/a.png")` a file on disk. Nothing is fetched from the web: import a picture into a note first. `:alt` and `:title` are kept, and `:width` and `:height` are CSS as the tag takes them (`"320"` is pixels, `"50%"` or `"40vh"` what they say). `(audio "Title")` and `(audio :path "~/a.wav")` are a sound the same way, and take `:loop` and `:muted`.
- `:open #t` makes a bare attribute, and `#f` leaves it out. `br`, `hr` and `img` take no content.
- Text is always escaped, and every call is checked: an unknown attribute, an event handler (`on…`) or a `javascript:` address is an error at that call, and so is an `img` with a `:src` on the web. A `:style` is cleaned when the page is written: a property the page does not allow is dropped and the rest stay. See [How to use tags](How%20to%20use%20tags.md) for the style rules.
- A true/false value is not content; use `(if x node "")`.

## Draft scripts: write a table out for you

Typing the same row over and over is a job for a script, and for a script that only has to run once. A
`<script draft>` makes text for the note, shows it in a box, and keeps it when you press the button:

```coqui
<script draft>
(table
  (tr (th "n") (th "n x 2"))
  (map (lambda (n) (tr (td n) (td (* n 2)))) '(1 2 10)))
</script>
```

The box shows the text the script makes (here a table, with its pipes lined up). **Keep in the note** writes that text
into the note under the script, and the script becomes `<script draft disabled>`: it stays, so you can see where the text
came from, but it no longer runs or shows. What it wrote is the note's own text now, and you edit it by hand like any
other. The script must stand on lines of its own.

A draft script gives either a page built with the functions above, which is written as note text (headings,
paragraphs, quotes, lists, tables, bold, italic, strike, underline, code, links and `<hr />`), or plain text, which is
written as it is (`string-join` and `format` make rows by hand). A page that a note cannot say is refused, with why:
a `div` with a class, a line break in a cell, bold glued to the next letter. Nothing is written until it can be written
exactly as the box showed it. A cell of text that starts with `=` is kept as text, not made a formula; give text if you
want a formula. To redo a draft, delete the text it wrote and remove `disabled`. `disabled` works on any script.

## Your own tags and styles

A script can also define tags and style rules for its note: `(def (name args) @{...})` and `def-xml` make a tag, and
`def-css` a style rule. They are described in [How to use tags](How%20to%20use%20tags.md). Scripts in the same note share them, so a function you define
is there for every script below it.

## When something goes wrong

The error shows where the script stands, in a small red badge: what kind of mistake it is, then the reason, with names in
italics. The page carries on. Common ones:

| Message                                 | Usually means                                                              |
| --------------------------------------- | -------------------------------------------------------------------------- |
| **Undefined** *x* is not defined        | a name that is misspelled, or that nothing here defines                    |
| "a keyword is not a function"           | a list of keywords written without the quote: use `'(:a :b)`               |
| "… took too long and was stopped"       | an endless loop; fix the script                                            |
| "the scripts of this note were stopped" | an earlier script of the note took too long, so the later ones did not run |
| `format: …`                             | a `%` directive that does not fit its value                                |

## What a script's reads mean for other notes

Links a script makes count as links: `:linked-to` and `:linked-from` find them, but renaming
a note does not rewrite them, since they are not in the text. A note's title written in a script is in the text, and
renaming the note renames it: `(note:read "Vegeta" :power)`, `(field :power "Vegeta")`, `:note "Vegeta"`, `:tag "Vegeta"`,
wherever a call takes a note. The same words as plain text, `(display "Vegeta")`, are left, and so is a title a script puts
together, or a call of your own takes. When you
save a note, every page whose scripts looked it up or queried for it is brought up to date.
Pages themselves are not stored; they are built each time you look at them.
