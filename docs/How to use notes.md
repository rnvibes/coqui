# How to use notes

How to use Coqui: vaults, notes, writing, links and fields. Two other pages go further:
[How to use tags](How%20to%20use%20tags.md) for tags (links, images, inputs, your own tags and styles) and
[How to use scripts](How%20to%20use%20scripts.md) for notes that compute. Keys are in [Hotkeys](Hotkeys.md).
Notes are written in **Rana**, Coqui's small markup language: mostly plain prose, with a few marks and tags. Every new vault also has a note called **How to write a note**, which shows each mark twice:
what you type, and what you get.

The notes Coqui ships (the guides) are the app's, not yours. A search finds only your own notes; the gear in the Notes
panel shows Coqui's too, in the list and in search. A shipped note has no editor, and a save, a ticked box or a bound
input in it is refused: **File ▸ Clone** makes a copy, which is yours. Templates are the exception, since they are
shipped to be edited. A note you title `@:/...` yourself, a library or a journal day, is your own.

## Vaults

A **vault** is where your notes live: one encrypted file, opened with a passphrase.

- **Scratch vault.** *New* on the start screen opens a vault in memory. Nothing is saved, so it is lost when you close the app. Press Cmd+S (or type `:saveas`) to keep it: choose a place, a passphrase and the same passphrase again, and you carry on in the saved vault.
- **Open a vault.** The start screen lists the vaults it knows. Pick one, type its passphrase and press *Unlock*, or use *Open file…* to find one. *Remove from list* only forgets it; the file stays where it is.
- **Lock.** `:lock` closes the vault and returns to the start screen. A scratch vault asks first, because it would be lost.
- **Delete.** File ▸ *Delete Note…* (Cmd+Backspace) and *Delete Vault…* (Cmd+Shift+Backspace) both ask first, and there is no undo. Deleting a vault removes its file; the backups already made of it are kept.
- **Backups.** A saved vault is copied when you open it and when you close it (`:lock`, or quitting the app), if it changed since the last copy. A copy is encrypted with the vault's own passphrase and is checked before it counts. The newest three are kept, and the last of each of 7 days and of 4 weeks. `:backups`, or *Backups…* on the start screen, lists them: *Restore…* makes a new vault file from one and writes over nothing. They are in Coqui's data folder (on macOS, `~/Library/Application Support/app.coqui/backups`), so they do not help if the disk itself is lost: copy that folder or the vault elsewhere for that. If a copy cannot be made, a message says so, and every earlier one is kept.
- **Updates.** A vault from an older Coqui is brought up to date when it is opened, all at once or not at all, and only if it could be backed up first. One from a newer Coqui is not opened, and is left as it is. (Apps from before this rule do not check: do not open one vault with two versions of Coqui.)
- **Without Coqui.** `coqui-export VAULT FOLDER` takes every note out of a vault with its passphrase alone, as plain files. It is a program of its own, in `export/`, in Coqui's source.

There is no account and no sync, and your notes stay on your computer, unless you share some with a program
that sends them on: an AI client you connect may use a model in the cloud (see [How to share notes with an AI](How%20to%20share%20notes%20with%20an%20AI.md)).

## A note

Every note has a title, some text, and optionally tags and fields. The **sidebar** has a tab
bar with two tabs. **Notes** lists all your notes: click one to open it; the open one is only
named. **Files** browses the files on your computer: a Markdown file opens on the stage, and an
image or Markdown file can be kept in the vault (see *Reading a Markdown file* below).

### Title

The title is the note's name, and it is how other notes link to it. It must be unique, and
case counts: *Dose table* and *dose table* are two different notes. A title cannot contain
`|`, `[`, `]`, `"` or a line break. Rename a note and every link to it is rewritten for you,
in other notes' text and in their fields.

Every note has a title. A note saved with none is named **Note**, and the next **Note/1**, **Note/2** and so on,
the first number that is free; the title box shows the name it was given. A title you type that is taken is an
error, not a new number. A note that has a title cannot be blanked: saving it with the box empty is refused, since
that would be a rename and rewrite every link to it. (Notes saved before this rule may still have no title; they get
one the next time they are saved.)

### Tags

Type a tag in *add tag* and press Enter (or a comma); the × beside a tag removes it. Tags group notes,
and a script can ask for all the notes with a tag.

### Fields

A field is a named value on a note, like `dose` = `5`. Type a name and a value and press
*+ ADD*. Coqui looks at what you typed to decide the kind:

| You type                                         | It is                                     |
| ------------------------------------------------ | ----------------------------------------- |
| `5`, `-3`, `2.5`                                 | a number                                  |
| `true`, `false`                                  | true or false                             |
| `2026-11-09`                                     | a date: the whole day                     |
| `2026-11-09 14:30`, `2026-11-09T14:30:15`        | a moment, to the minute or the second     |
| `T14:30`                                         | that time today                           |
| `2026-11-17 15:00 America/New_York`, `T15:00 ET` | a time on a zone: one moment in the world |
| anything else                                    | text                                      |
| `"5"` (in quotes)                                | text, even though it looks like a number  |

A time written without a zone is *floating*: it means that reading wherever you are, so a routine at
`09:00` is 9:00 in whatever zone your computer is in, and follows you when you travel. A time written with a zone
after it is one moment, anchored there: a call at `15:00 ET` is 12:00 on a Pacific computer, and stays that moment
as you move. `ET`, `CT`, `MT`, `PT` (also `EST`, `Eastern` and the like) and `UTC` are understood, and any zone by
its IANA name (`Europe/Paris`); the short names are the real zone with its daylight saving time, since a fixed
offset is never what is meant. A date has no zone, because it is a day and not a moment, and so a zone after a
date makes the value text. What you wrote is kept as written, and a date-time control on the page edits it in its own
zone and keeps the zone. A field that is a floating time of day or a zoned one is labelled so in the field editor,
with a note in red for what is not built yet (a button to add a zone, which will show after hovering 3 seconds).

Open decisions for time fields, which the note in red points to:

- Adding a zone to a floating time: does it keep the reading (15:00 here becomes 15:00 there) or convert the moment (15:00 here becomes 18:00 there)? The zone picker waits for this.
- A change of this computer's zone while the app is open is noticed only when the vault is next opened.
- A date-time control cannot show a zoned time in your own zone: it edits the reading in the time's zone and keeps the zone. A field can hold several values: add the same name again. Once a field has a kind, a value of another kind is refused, so a number field stays a number. Fields can be shown on the page and edited from it; see `input` and `view` in [How to use tags](How%20to%20use%20tags.md).

### Type

The *Type* dropdown says how the text is read:

| Type                   | Reads the text as                                                                                                                                                                                                                    |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **Rana** (the default) | Coqui's markup language, described below. Links in it connect notes                                                                                                                                                                  |
| **Markdown**           | Markdown, shown and nothing more: no links between notes, no tags, no scripts                                                                                                                                                        |
| **REPL**               | The log of a REPL, read as Rana (each input is a block of its own). Its fields are its environment: `prompt`, `prelude`, and every other field is a variable of that name. See [How to use the REPL](How%20to%20use%20the%20REPL.md) |
| **Scheme**             | Scheme source, as typed. Another script loads it with `(require "Title")`; it is also how global script declarations are kept                                                                                                        |
| **Plain text**         | Exactly as typed: no marks, no links                                                                                                                                                                                                 |

## Reading and editing

A note is either on show (**View**) or being edited (**Edit**). In View, press `i` to start
editing; the editor uses Vim keys, and you start in insert mode. Press **Esc twice** quickly
to save and go back to View of the same note. If a save fails, you stay in the editor and the reason is shown.
Esc only ever backs out of the editor: in View it does nothing, and a new note left empty goes back to the note you were on.

The header stays at the top as the text scrolls, and is empty but for the lock, which unlocks the note to be edited in place
([How WYSIWYG mode works](How%20WYSIWYG%20mode%20works.md)), until you point at it, or rest on the text for 3 seconds. Then it
shows its buttons on the left (Side by Side, which opens a second pane, see [Hotkeys](Hotkeys.md), and the menu), on one line with the sidebar's own row of icons, and the
note's title on the right, then its icon (from its `icon` field, such as `icon:book-open`).

While you edit, the well at the foot of the note has the toolbar, and the title, type, tags and fields under it. The toolbar
stays in view at the bottom however long the note is. It has a button for each inline format: bold, italic, underline,
strikethrough, monospace, small, highlight, subscript, superscript and inserted. Select some
text and press a button to wrap it; press it again to take the format off. Point at a button to
see what it writes. Cmd+B, Cmd+I and Cmd+U do the first three from the keyboard. Cmd+N starts a
new note, and Cmd+S saves. The toolbar is there for notes written in Rana only.

Right-click a note you are reading and choose **New Tagged Note** to start a note tagged with it. While the Notes tab shows
titles as a tree (one of its *Title* marks is pressed), the new note is also under this one in the tree: from `A/B/C` its
title starts as `A/B/C/`, with the cursor after it. Its `caption` field is then the last part of its title (`D` for
`A/B/C/D`) unless you give it one, and follows that part when you rename the note. Left as it was started, it is not kept.

**Edit ▸ Find** searches the note's text in the editor: **Find…** (Cmd+F) opens the search bar under it, **Find and
Replace…** (Cmd+Option+F) opens it at the replace field, **Find Next** and **Find Previous** (Cmd+G, Cmd+Shift+G) go to the
next match and the one before, and **Use Selection for Find** (Cmd+E) looks for what is selected. A note being read is
opened to edit first. Paste (Cmd+V), Undo and Redo work in any Vim mode, not only in insert mode.

The **Extract** button at the end of the toolbar moves the selected text into a note of its own.
A window called EXTRACT-TRANSCLUSION opens with the text, an empty title and a tag naming the
note it came from. Give it a title and press **Extract**: the new note is saved, and the
selection is replaced by `<transclude note="Title"/>`. Cancel leaves everything as it was. The
note you are editing is saved as usual, so leaving the editor without saving it leaves the new
note in place and the text still in the old one.

The status line shows the mode, the title and tags, a word count, the line and column, and
how far down you are. Colours in the editor follow the markup: headings, marks, tags, and the
Scheme inside scripts.

You never lose work to a mistake in the text: errors are listed above the note with their
line numbers, the rest still shows, and the note always saves.

## Writing

Most of a note is plain prose, and a few marks do the rest. A blank line starts a new
paragraph; a single line break is only a space.

### Headings

One to six `#` and a space: `# Title`, `## Section`.

### Text styles

| You type                          | You get           |
| --------------------------------- | ----------------- |
| `**bold**`                        | **bold**          |
| `_italic_`                        | *italic*          |
| `__underline__`                   | underline         |
| `~strikethrough~`                 | ~~strikethrough~~ |
| `` `code` ``                      | `code`            |
| `fight -- much`                   | fight — much      |
| `Wait...`                         | Wait…             |
| `a -> b`, `a <- b`                | a → b, a ← b      |
| `&darr; &frac12; &forall; &bull;` | ↓ ½ ∀ •           |

Character references work for arrows (`&larr; &rarr; &uarr; &darr; &harr; &rArr; &hArr;`), maths and logic
(`&times; &divide; &plusmn; &ne; &le; &ge; &infin; &sum; &radic; &forall; &exist; &and; &or; &not; &isin;`),
fractions (`&frac12; &frac34;` and the rest), Greek letters (`&alpha; &pi; &Omega;`), bullets and ticks
(`&bull; &middot; &check; &cross;`), and numbers (`&#8595;`, `&#x2193;`). Another `&name;` stays as typed.

A mark opens after a space or at the start of a line and closes before a space or
punctuation. So `user_profile_id`, `2 * 3` and `x < y` stay as typed. Marks nest, and a
backslash makes a mark plain: `\*not bold\*`. The tags `<em>`, `<strong>`, `<small>`,
`<mark>`, `<sub>`, `<sup>`, `<del>` and `<ins>` do similar jobs; see [How to use tags](How%20to%20use%20tags.md).

### Lists and tasks

A list line starts with marks and a space. `*` is a bullet, `+` is a numbered item, and each
mark is one level of nesting:

```coqui
+ one
+ two
+* a bullet inside two
+* another bullet
+ three
```

Add `[ ]` or `[x]` after the marks for a task. **Click the box** on the page to tick it: the
note's text changes to match, and it is saved like any edit.

```coqui
* [ ] write the note
* [x] open the guide
```

A line without marks continues the item above, and a blank line ends the list. An item can
be one level deeper than the one above it, no more.

### Quotes

Start lines with `>`. A `>` alone on a line separates paragraphs inside the quote; a line
without one ends it.

```coqui
> Stand firm, or the hill will be our tomb.
>
> A quote can hold **marks** too.
```

### Tables

Rows of cells between pipes. A row of dashes under the first row makes it the header, and
colons align the columns (`:---` left, `:---:` centre, `---:` right). A pipe inside a cell
is `\|`.

```coqui
| Tissue | Receptor | Result |
|:---|:---:|---:|
| SA node | beta1 | slower rate |
| Kidney | beta1 | less renin |
```

To line the pipes up, press Alt twice in the editor (the formatter, see [Hotkeys](Hotkeys.md)).

#### Formulas in a table

A cell that starts with `=` is a formula. The page shows its answer (hover to see the formula), and Edit shows what
you wrote. Cells are named as in a spreadsheet: a column's letter and a row's number, with the header as row 1.

```coqui
| Name | Power | Age |
|---|---:|---:|
| Goku | 132999 | 24 |
| Krillin | 33,671 | 25 |
| Frieza | 11212311 | 431 |
| Total | = (SUM B) | = (AVG C) |
| Goku and Krillin | = (SUM B2:B3) | = (* C2 2) |
```

- `B2` is one cell, `B2:C3` a block of cells, and a capital letter alone, `B`, is every number below the header in that column.
- `(COL "Power")` is a column by the name in its header (case, spaces and a leading `:` do not matter), and `(COL "Power" :begin 2 :end 3)` only those rows. Leave `:end` out for the last row.
- `SUM`, `AVG`, `MIN`, `MAX` and `COUNT` take numbers and lists of numbers, in capitals or not. Anything else is the Scheme of a `<script>`: `(* B2 C2)`, `(/ (SUM B) (COUNT B))`, `(fold + 0 (COL "Power"))`.
- A number can have commas (`33,671`). An empty cell is 0 on its own and left out of a list. A cell of text where a number is needed makes the formula say so, and so does a formula that needs its own answer (`circular reference`).
- A formula can use another formula's answer by naming its cell, but a column (`B`, `COL`) leaves the formulas out, so a total at the foot of a column is not part of its own sum.
- To write a cell that starts with `=` and is not a formula, put a backslash before it: `\= 5`.

## Links

A link names a note by its exact title:

```coqui
See [[How to write a note]] or [[the guide|How to write a note]].
```

The tag form, `<link to="How to write a note">the guide</link>`, means the same.

- The text before the `|` (or between the link tags) is the label; with none, the title is shown. A link in double brackets sits on one line, and a `|` in it is never a table cell edge.
- A link to a note that doesn't exist yet is shown in italics, as a promise. Click it to start that note. It is created when you save, and every link waiting for it starts working.
- `to` can also be a web address (`https://…`) or `mailto:…`. A web link opens in your browser, never in the app's window.
- Links inside code, scripts and backticks are not links.
- Deleting a note leaves links to it as written; they go back to being promises.

## Showing one note inside another

`<transclude note="Dose table"/>` puts that note's page right here. The included note runs as
itself: its own scripts, its own tags and styles. A note that includes itself, directly or
through others, shows an error in that place. The same page used several times is built once.
To make one from text you already have, select it and press Extract in the editor's toolbar.

## Bringing in files

Drop files on the window, or use File ▸ *Import File…*. When it is done, a message says what happened and the first new note is shown; if nothing came in, you stay where you were.

| File                                                       | What it becomes                                                                                                                                                       |
| ---------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `.rana`, `.md`, `.org`, `.txt`                             | a note titled by its file name. A file that differs from the note of that name is asked about                                                                         |
| PDF, EPUB                                                  | a reference in the Library                                                                                                                                            |
| `.bib`, `.nbib`                                            | a reference in the Library for each entry in it                                                                                                                       |
| an image, `.html`, `.tid`, an Office file, a `.gguf` model | a note, made as the Files tab makes it                                                                                                                                |
| a recording: `.m4a` (Voice Memos), `.mp3`, `.wav`, `.flac` | a note with a player and, under it, what is said in the recording                                                                                                     |
| any other text                                             | marked up as Rana by the model of new chats where it recognizes the markup or structure, and otherwise kept as it is. Code, data and logs are always kept as they are |
| any other binary                                           | not taken, and the message says so                                                                                                                                    |

**Already there.** A file the vault holds is not made again: it is opened, and the message says it was skipped. Text is recognized by its contents, whatever it is now called, and a PDF or EPUB also when it has been moved or renamed. A PDF with the DOI and title of a reference you have joins that reference.

**A recording.** It is transcribed on your computer; nothing is sent anywhere. This needs a speech model: put Qwen3-ASR and its `mmproj` file, both `.gguf`, in `~/Models`. Dropped on the text of a note you are editing, the player goes in there at once and the transcript under it when it is ready; you can go on writing. If you leave the note first, the transcript becomes a note of its own (for a locked note it is not kept: drop the recording there again). Read a transcript over: names are often misheard, and noise can be taken for words. A stretch the model could not follow is marked `[not understood, 2:00 to 4:00]`. The sound stays in its file, and the player stops working if the file is moved.

**A DOI.** Drag a `doi.org` link (or any link or text that is one DOI) onto the window: doi.org is asked what it names, and the reference is added to the Library with its BibTeX fields. One the Library has already is opened instead. This sends the DOI to doi.org.

**BibTeX and PubMed entries.** The top of the Library panel takes a `.bib` file, or the `.nbib` file PubMed's Cite button gives, dropped there or chosen. Copied entries need no file: with the Library open press Cmd+V, or its **Paste BibTeX or .nbib** button. Every entry becomes a reference, and one the Library has (the same DOI and title, or the same title, first author and year) is not made again. A reference keeps the cite key its entry came with; one with no key, or with a record's name for a key (`DBLP:conf/...`), is given one. LaTeX's accents and escapes become the characters they stand for, and BibLaTeX's names BibTeX's (`journaltitle` is `journal`, `date` is `year` and `month`). An entry that is broken is named, and the others are still added.

A note made from a file says where it came from (`coqui:captured-path`), and, unless it is an image, a reference or a model, when (`coqui:captured-at`) and how its text was made (`coqui:captured-by`: `prefab`, `model` or `verbatim`). The file on disk is not touched. A dropped folder gives its `.rana`, `.md`, `.org` and `.txt` files.

## Keeping an image in the vault

An image shown from a file on your computer (`<image path="...">`) is only as permanent as the file. Point at it in
View and press the button in its upper right corner: the image is copied into the vault as a note named after the
file and tagged with its extension (`png`, `gif`...), with a field `coqui:captured-path` recording where it came
from and fields for its size and colour (`width`, `height`, `colorscale`). A photograph also gets its
EXIF as fields named as EXIF names them, location included (`GPSLatitude`, `GPSLongitude`). The tag changes to
`<image note="Title"/>`. The file is not touched. The same file twice makes one note. Images over 10 MB are refused.
An image note has no text; in Edit you see the picture above its fields, and change its title, tags and fields.

## Reading a Markdown file

In the Files tab, click a `.md` or `.markdown` file to read it on the stage, in the place of the note. Nothing is saved or
imported, and it is not a note: it is only drawn, as in a Markdown note (links are not followed, raw HTML shows as text). A picture the
file points at is looked for from the file's own folder; when it is not there you see a placeholder that says
"image not found". There is no size limit. A long file is drawn a piece at a time as you scroll down it, so it opens
at once, and text you select stays selected as more is added. Esc, a note in the sidebar, or the Notes tab puts the
note back; the note you had open is untouched underneath.

Images and Markdown files have a button in the upper right corner of the stage that keeps the file in the vault. An
image becomes an image note (the same picture twice is one note); a Markdown file becomes a Markdown note holding its
text, up to 2 MB, tagged `md`, with the path it came from in `coqui:captured-path`. The note it makes is then shown.
The file on disk is not touched, and a Markdown file's relative pictures are not followed into the note.

A file is never kept twice. When you open one that is already in the vault, the corner shows a check mark instead, and
pressing it opens that note. The match is by checksum, so a copy under another name or in another folder counts, and
so does a file whose note you have since edited. A Markdown note records the checksum of the file in
`coqui:captured-sha256`; an image note is found by its bytes. If the file changed since it was kept, the button is
there again with a hint naming the earlier note, and pressing it makes a new note.

## Models

The first new chat, when new chats have no model, opens a setup. It reads what this computer is (its GPU, memory and free disk), searches Hugging Face for the words you give it, and shows only the models it can run; or you choose a `.gguf` file you have. `:model-setup` and **Set Up…** in a chat's header open it again. Nothing is sent until you search, and then only the words and the order. A model is left out when it is too big, when llama.cpp does not load its kind, when it has no chat template, or when it asks for an account. Whether one fits is an estimate, with room for a chat's context; of its versions the largest of up to 6 bits that fits well is suggested. Nothing is downloaded until you press Download, which says the file, its size, its licence, where it is from and the folder (`~/Models`, unless you choose another), in which the model has a folder of its own. A download can be hidden, stopped and gone on with, and is kept only if its checksum is the one Hugging Face lists. A projector (the part that looks at pictures) whose header has the same name as the model's is proposed, and used only if you leave it chosen. What the setup saves is what this chapter describes: a note for the model, one for the projector, and the `model` of `@:/template/chat`. The choosing is teke's (`teke-select`); Coqui shows it.

A model a chat can ask is a `.gguf` file on your disk. Open one in the Files tab and press the import button: only its header is read, and a note is made of what it says. The file stays where it is, and nothing is copied.

A model's note is one with a `model-file` field:

| field                                                                                      | what it is                                                                                                                                                                                                                                     |
| ------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `model-file`                                                                               | the file's name, to read                                                                                                                                                                                                                       |
| `path`                                                                                     | the full path of the file. Nothing is looked up by a name; if you move the file, change this                                                                                                                                                   |
| `quantization`, `architecture`, `parameters`, `file-size`, `context-max`                   | what the header says                                                                                                                                                                                                                           |
| `capabilities`                                                                             | what it can do: `chat`, `tools`, `embed`, `vision`, `audio`, and `projector` for an mmproj file, with spaces between. The header cannot tell `code` or `decision`, nor `vision` of a model whose projector is another file: add those yourself |
| `mmproj-model`                                                                             | the full path of its projector, or a field of its note: `{{My projector::path}}`                                                                                                                                                               |
| `context-window`, `max-tokens`, `temperature`, `top-p`, `top-k`, `min-p`, `repeat-penalty` | what its chats use where they say nothing                                                                                                                                                                                                      |
| `lazy-load`                                                                                | `true`: loaded at the first question. `false`: loaded when a chat of it is opened                                                                                                                                                              |
| `unload-after`                                                                             | seconds after the last answer until it is let go (`90`, `2.5`); `0` is at once, blank is never                                                                                                                                                 |

The bar on the right of a chat is what that chat is set to; the gear at the end of the modeline shows it and puts it away. **Chat** is its title, which is changed there: links to the chat follow. The sparkle beside it has the chat's model title it from what was said; a chat with nothing in it keeps its title, and the model is not asked. **Thinking** is whether the model thinks before it answers, and **Reasoning effort**, which is there when it does, how hard: a model whose template takes no level pays it no mind. Max tokens and context window, left empty, are the model's own, shown in grey. **System prompt** is the chat's `system-prompt` as it is written: text, or calls such as `@(note "Some prompt")`, which are run each time the model is asked.

**Speaking a message.** The cursor in the box of a chat is a record button: see *Speaking instead of typing* below. Nothing is sent until you send it.

A chat note keeps more than the conversation: what the model thought, in a `<thought>` block (when `save-thoughts` says so), and each tool call it made with what came back, in a `<tool name="...">` block, both above the answer. They are the log of how it got there, and they stay in the note, but the model is not given them again: on the next question it is given only the questions and the answers (an answer that was all tool calls is given as `(no reply)`), and so is the model that titles the chat. Tool calls kept before the `<tool>` block, between `**tool call begin**` and `**tool call end**`, are left out the same way.

A chat's header is a row at the top of its note, which stays there as the text scrolls. Rest the pointer on the text for 3 seconds and it shows: how many tokens the chat and its thinking are, about, then **Set Up…** and **Set Model** (or **Change Model**), which takes a `.gguf` file, makes its note if it has none, and sets this chat; its tooltip says which model it is. **Set Up…** sets this chat and new ones. For what new chats begin with, open `@:/template/chat`: it has the same bar and header, and every field a chat reads, so you can see what there is to set. Those with a value are the chat's own (`system-prompt`, `thinking: on`, `coqui:shell: off`, `coqui:tool-rounds: 8`); the rest are blank, and so the model's own, and each shows in grey what it comes to (the projector the setup chose is the model's, so its path shows under `mmproj-model`): `reasoning-effort` (the model's template's, xhigh for Qwen), `thinking-budget` (4096), `save-thoughts` (false), `mmproj-model`, `context-window` (32768), `max-tokens` (8192), and the sampling ones, `temperature`, `top-p`, `top-k`, `min-p`, `repeat-penalty`, `frequency-penalty`, `presence-penalty`, `typical-p` and `seed` (llama.cpp's). A vault from before is given the fields its template lacks, once, keeping what it says. Or put the model's title in that chat's `model` field. `model` can also be the full path of a file. Any other setting a chat leaves blank, or does not have, is its model's own, and then the default. Give the chat the field to set that chat alone; `mmproj-model: none` is a chat that takes no pictures.

A setting can be a field of another note, `{{My projector::path}}`, or of the note it is in, `{{::path}}`, or one `@(...)`, which can read notes and cannot act. `frequency-penalty`, `presence-penalty`, `typical-p` and `seed` are read too.

One model is in memory at a time: another is loaded once the first is done answering and is let go. The bar under a model's note says how it is, and loads it or lets it go. Locking the vault lets it go. In a script:

| call                                               |                                                                                     |
| -------------------------------------------------- | ----------------------------------------------------------------------------------- |
| `(model:status "Title")`                           | `unloaded`, `loading`, `loaded`, `busy`, or `failed: ` and why                      |
| `(model:loaded? "Title")`                          | whether it is in memory                                                             |
| `(model:load! "Title")`, `(model:unload! "Title")` | ask for it, without waiting. In a REPL, a chat or a tool; not in a page being drawn |

## Speaking instead of typing

In the box of a chat, and in a note you are editing as its page, the cursor is a record button. Rest the pointer on it and it turns into a red microphone. Press that and talk: your words type themselves there about a second after you say them, and the button, now a stop button, goes along with them. Press it again to stop. The last words are written, and the cursor is after them. **Cmd+Shift+D** starts and stops it too.

- **Just after a click** the pointer is on the cursor already, and it stays a cursor: move the pointer away and back. Typing makes it a cursor again, and dragging from it selects text.
- **Faint words** may still change: the model hears a word better once it knows what follows. At a pause of about a second the phrase is heard once more as a whole, and only then is it part of the note.
- **Quote unquote**, said aloud, puts the rest of what you say, up to the next pause, in quotes: *he says quote unquote socialism is scary* is written `he says "socialism is scary"`.
- **One undo** takes back one phrase.
- **A slow Mac.** The first time, Coqui times how long the model takes over 10 seconds of speech. If that is more than 0.6 seconds it says so, and your words may come late. If it is more than 2 seconds, they are written at each pause instead of as you say them. Other work for the graphics processor, such as a chat being answered, slows it too, so a Mac found slow is timed again at the next recording.
- **Leaving.** Esc Esc waits for the last words and saves them with the note. Opening something else turns the microphone off, and what was not written yet is dropped.
- **Where it is not.** The plain Rana text of a note, notes of other types, and the inside of an `@(...)`.

It needs the same speech model as a recording (see *Bringing in files* above), and the first words take longer while that is loaded. The sound stays on this Mac and is not kept. macOS asks once whether Coqui may use the microphone; that is changed in System Settings, under Privacy & Security, Microphone.

## Letting a chat run commands on this Mac

Give a chat the field `coqui:shell: on`, and its model has two tools. Each takes a command line and runs it in `zsh`, so
pipes, `&&`, globs and `$VARS` work, starting in your home folder.

- **`run`** runs without asking, in macOS's sandbox. It reads anywhere you can, but for your keys and tokens (`~/.ssh`, `~/.gnupg`, `~/.aws` and the like), your keychains, what browsers, Mail and Messages keep, `.env` files, and Coqui's own folder and vaults. It writes nothing (but a temporary folder of its own, gone when it ends) and reaches no network. It runs for at most 15 seconds. Ask it what is in `~/Downloads`, how big a folder is, or what `brew outdated` says.
- **`run_as_me`** runs as you, with all your rights, for what `run` cannot do: `brew upgrade`, changing a file. Coqui asks first, showing the command, with **No** chosen; no answer in two minutes is a no. It has no time limit: the stop button ends it. A chat started from a REPL, where no one can answer, never runs it.
- **Never `sudo`.** A command with `sudo` in it is not run, by either; when something needs an administrator, the model says what to run, and you run it.
- **Each call** is kept in the chat as a `<tool>` block, the model is given at most 8 KB of what a command says, and the same command twice in a row is not run again.
- **macOS may ask** whether Coqui may open Desktop, Documents, Downloads or another guarded place, the first time a command goes there.

`coqui:tool-rounds` is how many rounds of tool calls one reply may make, these and the vault's: 8 when it is empty, `0` for
no tools at all, `none` for no limit. Both are `coqui:` fields, so a chat's tools cannot change them without asking. What is
to come is in `design/SHELL.design.md`, in Coqui's source.

## The journal

`:journal` opens today's journal, and `:journal 2026-11-13` opens that day's. A day is a note of its own, titled
`@:/journal/2026/11/13` and tagged `Journal`, and it starts with the date as a heading and an `<interstitial-log date="2026-11-13"/>`. It is
an ordinary note: write about your day in its text as you like. The note is not saved until something is written in
it, so looking at a day leaves nothing behind.

The window opens on today's journal: the day's note when you have written in it, so the day goes on where you left it,
or a fresh one when you have not. Left open over midnight, a window still on that day, and being read rather than
written in, turns to the new day; a day nobody wrote in was never saved, so nothing is left of it. Settings ▸ Vault ▸
Opening has the window open on a blank note instead.

The `<interstitial-log/>` (or `<interstitial-log sort="descending"/>` to list the latest entry first; `ascending` is the default, and
sorting is by time alone) shows a table of the time of each entry and what happened then. Its first row is the box to log
the next entry, with the time that entry will have beside it, as a clock that keeps up to date (its colon blinks, the
times of the entries below do not). The box is a three-line note editor, with the same Rana and Scheme grammars,
syntax highlighting, formatting shortcuts and completion, without a toolbar. Under the clock are two buttons: the pencil writes as
the page looks, which is how the box starts, and `</>` as plain Rana text. Shift+Enter adds a line. Type in the box and press Enter: the entry goes in under the current minute
(`9:31`), and the box is ready for the next one. A
second entry in the same minute is added to that minute, as a paragraph of its own. Each entry is a field of the note
named for the time (`09:31`, with the zero, so the entries stay in order), and its text is markup, so a checklist
(`* [ ] call back`) can be written in it and ticked in the log. The same two buttons are under the time of every entry, and open it
to be edited in its place: Enter keeps it, under the time it has, and Escape leaves it as it was. An entry left empty is taken
out of the log. You can add and change entries in the field editor too, which is how to log something at a time that has passed.

A log can be switched off, which takes the box away and leaves the entries. `<interstitial-log disabled/>` is off (`disabled` by
itself means `disabled="true"`). `date="2026-11-13"` says which day the log is for: when that is not today, the log
switches itself off, since an entry made now would be stamped with a time that is not of that day. That is why a day's
journal is made with its date, and why yesterday's note shows its log without a box. `disabled="false"` ignores the
date, so the box is there on any day, and what you log is stamped with the time you log it: those times are not the
day's, and writing `disabled="false"` is how the note says so. With no date and no `disabled`, the box is always there.
A log with no entries and no box shows nothing.

## Templates

A note of type Template is what other notes start as. It is never shown as the note it makes: it is a filled-out
example, and a note made from it is a copy. Editing a template changes every note made from it afterwards, and
leaves the ones already made alone. A template's `coqui:creates` field says the type of the note it makes; its tag
`template` lists it under Templates and is not copied.

A new vault has these, under `@:/template/`:

| Template     | Makes                                                              | Starts with                                                                                                                           |
| ------------ | ------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------- |
| `chat`       | a chat                                                             | the model and the settings a new chat begins with, including `thinking` (`on` or `off`); the icon `chat-dots`                         |
| `annotation` | a quote kept from a file you are viewing                           | tags `annotation` and the reference's title (or the file's name); the file's path in `coqui:captured-path`; the icon `book-open-text` |
| `reference`  | the entry for a file: author, year, publisher and so on            | the tag `bibtex`, the entry's fields by their BibTeX names, and a table of them                                                       |
| `journal`    | a day of the journal (`:journal`)                                  | the day's heading and its `<interstitial-log/>`; the icon `notebook`                                                                  |
| `event`      | an event, from a click on a day of a calendar                      | a `scheduled` field with that day, and empty `every` and `until`                                                                      |
| `repl`       | a REPL: a log of what you typed, run as Scheme (`:repl` makes one) | the fields `prompt` (`rana> `) and `prelude`; the icon `terminal`                                                                     |

A template shows the dashed-file icon in the sidebar, and its own label (such as "Journal Template") names it in lists: neither is copied onto the notes it makes.

A reference is the bibliographic entry; an annotation is a note of your own that names a reference by its title as a
tag, so a reference's annotations are the notes tagged with it.

A reference keeps its entry in BibTeX's own terms, each field a field of the note named as BibTeX names it: `author`
(people joined by `and`, each `Family, Given`), `year`, `publisher`, `journal`, `booktitle`, `edition`, `isbn`,
`doi` and so on. A field the work does not have is not there; nothing stands in for it. Two kinds of name take a
`bibtex-` prefix: one a note already uses for itself (the work's title is `bibtex-title`, since `title` is the
note's), and one BibTeX does not know (`bibtex-pubstate`), so a field of your own still counts as part of the entry.
The entry type (`book`, `article`, `inproceedings`, ...) is the field `entrytype`, and the note's title is the cite
key: the first author's family name and the year, `jaynes2003`, with a letter added when it is taken (`jaynes2003a`).

The entry is filled in from the file itself when you open a PDF or an EPUB: what the file says of itself, then its
first and last pages read by rule (a DOI, an arXiv id, an ISBN, the copyright year, the imprint, the edition), then
the local model for whatever is still missing, keeping only a title or authors the pages print, and last the file's
name for a title. Each only fills what is empty. The reference note is made the first time you quote from the file,
and the quote form shows its fields, the ones its type asks for first, to correct.

Notes from before this kept their entry as `bibtex-type`, `bibtex-authors`, `bibtex-year`, `bibtex-venue` and so on;
they are brought up to these names when the vault is opened, once, and the "Anonymous", "n.d." and "Untitled" they
stored for nothing are dropped.

The app fills in what it knows where the template has `{name}`: `{quote}`, `{path}`, `{file}` and `{reference}`
for an annotation; `{entrytype}`, `{key}`, `{path}`, `{table}` and each of the entry's fields by its BibTeX name
(`{title}`, `{author}`, `{year}`, ...) for a reference, whose entry fields are always the ones found; `{date}`, `{yyyy}`, `{mm}`, `{dd}` and `{heading}` for a journal day; `{date}` for an
event. A `{word}` the app does not know is left as written. A tag or a field that is empty once filled is dropped.
A template can have `coqui:title`, which says how a note made from it is titled when no title is given. Text that
starts with `(` is Scheme, run like a note's script with `now` (the time) and each input by name, and the text it
gives is the title: `(string-append "Chat " (format :time "%Y-%m-%d-%H:%M" now))`, or a counter,
`(string-append "Task " (number->string (+ 1 (length (note-query :tag "task")))))`. Any other text is the title as
written, with its `{name}` inputs filled. If the title is taken, `/1`, `/2` and so on are added: `blah blah`,
`blah blah/1`, `blah blah/2`. A program that fails or gives nothing stops the note from being made, and says why. The
shipped chat template titles chats this way.

A template is shown as the example it is, not as the note it makes. Each `{name}` in its text is a badge, `input: {name}`, and a tag that complains about one (an `<interstitial-log>` given `{date}` instead of a day) shows the badge, with the
complaint as its hover text, instead of an error. Other mistakes are listed as errors as usual. The badges come from
reading the template each time it is shown; nothing about them is stored.

If a template is deleted or damaged (a journal without its `<interstitial-log/>`, a reference without its `bibtex` tag) the app makes the note as it always did. `:restore-initial-notes` brings the shipped ones back.

## Locking a note

Any Rana, Markdown or plain text note of yours, or an image kept in the vault, can have a password of its own, besides the vault's. **Encrypt Note…**, in the menu at the
top right of the note (it shows with the pointer there), **File ▸ Lock Note…** or `:lock-note` asks for one, and the note becomes an encrypted one (its type is `vnd.note-encrypted`).

- **What is locked** is its text, its type, its tags and its fields. What stays readable is its **title** (links, unique names and telling it from a deleted note need it, so a title is visible to anything that can see the vault), its dates, and the *names* of its `coqui:` fields: their values are locked too, except `coqui:permissions`, `coqui:system-icon` and `coqui:keyring`. While it is open its tags and fields are shown as ever. An image it shows is a note of its own, and is not locked unless it is locked itself, or is in a keyring (below).
- **A locked image**, shown in another note, stands there as its name and a box for its password (and, when a keyring locks it, the keyring's name): its password there unlocks it, and the note shows the image. Its picture, caption and description are locked, and the hash that finds the same picture on import is dropped until the lock is taken off.
- **The password is not kept anywhere.** If you forget it, the note is lost, even with the vault open.
- **Unlocking** a note opens that one, to read and edit as ever; each save is encrypted. It is locked again by **Lock now** (`:lock-now`), after ten minutes with nothing done, or when the vault is closed.
- **Nothing else reads it**, locked or open: searches find no text, queries and scripts don't list a locked note at all (not as untagged, not in counts; only a query that asks for the type `encrypted` finds it), and other notes' scripts find no text, a note that shows it says *Locked note*, its links make no backlinks, and MCP clients and chats are not given it, whatever its permissions. A rename of another note is not followed inside it.
- **`:note-password`** changes its password, and **`:remove-lock`** makes it an ordinary note; the menu has both. Both ask for the password.
- **It does not reach back.** Backups and exports from before have the note as it was, and those from before a change of password open with the old one. Text you copied elsewhere is not locked.
- **Exported**, it stays locked with the same password: see below. `coqui-export` writes it out still encrypted.

The vault's own encryption covers a locked note too. What the lock adds is for when the vault is open, or the note is in a file
you gave away; there anyone can guess at it for as long as they like, so use a few unrelated words. Text that was open may stay in
this computer's memory until Coqui is closed.

The block is in the note's row, and needs no Coqui to read: PBKDF2-HMAC-SHA-256 (600,000 rounds) of the password and `salt`
makes a key for AES-256-GCM, which opens `source` and `page` with `coqui-note/1/<part>/<salt>` as the associated data.

### Keyrings: notes locked together

A keyring locks many notes with one password. **`:keyring NAME`** makes one, asking for its password twice: a note of the type
*Keyring*, titled `NAME`, whose own text (what the keyring is for) is not secret.

- **Tag a note `NAME`** and save it, and it is locked with the keyring. The keyring must be unlocked; while it is locked, the tag is refused. A note locked with its own password moves to the keyring's.
- **Unlocking one note of the keyring**, or the keyring note itself, unlocks them all, and **Lock now** on any of them locks them all. So do ten minutes with nothing done, and closing the vault.
- **A member shows no tags while locked**; it says which keyring locks it in its `coqui:keyring` field (the keyring's id). Open, its page shows the keyring's name as a tag again, which is how it stays in. Notes locked before this kept the tag, and move to the field the next time they are unlocked and saved.
- **Take the tag off** to take a note out of the keyring: it asks first, and the note becomes an ordinary one.
- **An image kept in the vault** joins a keyring the same way. Its picture, caption and description are locked; it is shown only while the keyring is unlocked, in its own page and in every note that shows it, and as *Locked image* otherwise.
- **`:note-password`** on the keyring, or on any note of it, changes the keyring's password. A note in a keyring has no password of its own.
- A note is in one keyring at most. A keyring with notes in it can't be deleted or renamed: take its tag off them first.
- Only a note's page puts it in a keyring: a script, an MCP client or an import cannot give a note a keyring's tag.
- **Exported**, a note of a keyring is listed as locked, with no page: an export's reader opens a note with its own password.

The keyring's key is random, and kept in the keyring note wrapped (AES-256-GCM) by a key made from its password as above, with
`coqui-note/1/ring/<salt>` as the associated data. A note of the keyring is a locked note whose block is version 2: it says the
keyring's id, its `salt` is the keyring's key's id, and its parts open with that key. See `design/KEYRING.design.md`, in Coqui's source.

## Exporting to HTML

**File ▸ Export as HTML…** (or `:export`) makes one file of your notes that opens in any browser, with no Coqui and no
network: a list with search and tags on one side, the open note on the other.

- **What is in it.** The notes ticked. Your own are, to begin with; what came from the web, chats, REPL logs and Scheme and CSS notes are there to tick. Settings, templates and the app's own notes are never in it, nor is a note whose `coqui:permissions` has `none` or `private`.
- **Only those.** Notes are drawn as if no other existed, so a query, a transclusion or a script shows nothing of a note left out. (What you typed in an exported note is there, even if it quotes another.)
- **Locked notes** are there to tick. One goes as it is encrypted in the vault, and the file asks for its password; a password opens every note in the file that has it. The title, tags and dates can be read without. What is shown is the note drawn by itself, so nothing of other notes is in it, and images it shows are encrypted with it.
- **As they are now.** What scripts made is kept and no script runs; math, code and charts are drawn. Boxes cannot be ticked.
- **Images** kept in the vault are inside the file. Audio, video, pictures on the web and files on this computer are left out.
- **Read before writing.** If something was left out, went wrong, or names a place on this computer, it is listed first.
- **The source** of each note is included only if you ask: it has comments and scripts too.

The file is **not encrypted** but for its locked notes: whoever has it can read all the rest. To share less, export less. It is for reading, and cannot be
brought back into a vault.

## What to read next

- [How to use tags](How%20to%20use%20tags.md): every tag, how to make your own, and how to style them.
- [How to use scripts](How%20to%20use%20scripts.md): notes that read other notes, query the vault and build tables.
- [Hotkeys](Hotkeys.md): the keys, and what Delete does.
- [How to share notes with an AI](How%20to%20share%20notes%20with%20an%20AI.md): sharing notes with an AI client.
- [How to use the REPL](How%20to%20use%20the%20REPL.md): the REPL note, a log you type into, and writing notes from it.

## Vault switching and quick capture

A Coqui session can keep several vaults open. The vault-name dropdown above the sidebar selects a vault. **Open or create a vault…** opens a
vault picker, where **New** creates an in-memory scratch vault. **Close \[vault\]…** closes the selected session. Switching vaults keeps each vault's
current note, editor selection and undo history. A vault file can be open in only one session. Each vault is unlocked
and locked independently.

**Quick Capture** in the toolbar or File menu opens a small floating window with the same Rana editor and
rendered preview as an ordinary note. Preview does not save. **Save** or **Cmd+Enter** creates an ordinary note in
the last active open vault. The destination stays fixed while a draft is being edited, including while hidden.
The close button or **Cmd+Esc** hides capture and keeps its draft; opening it again returns to Edit. The trash
button asks for a second click to discard. An empty draft creates no note. Failed saves keep the draft and show
the error. Preview controls are read-only; use the main app to follow links or interact with saved notes.

When there is no open destination, capture reuses an open scratch vault or creates one. Capture never asks for,
forwards, or remembers a passphrase. Locking its destination conceals the draft until that vault is unlocked
again, or the draft is discarded. Scratch notes and capture drafts live only for the current app session. Save a
scratch vault with its usual **Cmd+S** action, or transfer notes before quitting. Closing a scratch vault or quitting
asks before discarding its notes.

The keyboard button in the toolbar enables **double-Option** on macOS. macOS may require permission in
**System Settings → Privacy & Security → Input Monitoring**; return to the keyboard button and retry after
allowing it. The in-app action works without this permission. Two short taps outside Coqui open capture; holds,
chords and intervening keys cancel the gesture. Inside Coqui, double-Option keeps its editor formatting behavior.
If Claude Desktop also uses the gesture, disable or remap Claude's Quick access shortcut in its settings.
Closing the main window with a vault open logs out of it first (see *Closing and quitting* in [Hotkeys](Hotkeys.md)). With the gesture
enabled, closing it at the login screen keeps the session running; the Dock reopens the main window. Explicit Quit ends the
session. A fully quit app needs to be launched before it can listen for keys; no login or
background helper is installed.

Launching Coqui's executable with **`--capture`** opens only capture. If Coqui is already running, the launch is
forwarded to its existing session through a local, user-only window-action channel. Otherwise it starts a session
and capture creates its scratch destination. The launch channel carries no note text or credentials.

**Transfer notes between vaults** in the toolbar opens an app-only dialog. Select notes, choose another open
vault, and choose **Copy** or **Move**. A move commits the destination before removing anything from the source;
an interrupted move may leave a copy in both places. Conflicting titles or note identities are refused, and nothing
is overwritten: rename a conflicting note before retrying. Images, typed fields and individually encrypted note
payloads are preserved. Links and scripts continue to refer to titles; include related notes and images in the
selection when needed. System notes cannot be transferred. Scripts and AI tools cannot perform inter-vault
transfers.
