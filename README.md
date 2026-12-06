# Coqui

**Coqui is a local-first personal knowledge database where notes are records, views are programs, and every document is a query over the vault.**

```
<script>
(notes->table (note-query :tag "book" :field :year 1995)
              :fields '(:title "Title" :author "Author" :year))
</script>
```

That is a whole note: a page built from the vault every time it is shown, and rebuilt when any note it read changes.

## What makes it different

- **Notes are records.** A note has a title, tags, typed fields and content, kept in one SQLite file.
  Time fields are UTC spans, with Allen's 13 interval relations as an SQL function. Links name a title, and a
  rename rewrites every link, in other notes' text and in their fields.
- **Views are programs.** A `<script>` runs sandboxed Scheme ([Steel](https://github.com/mattwparas/steel)) when
  the page is built: no files, no processes, 2 seconds. It reads notes and returns a page. Scripts define their own
  tags (`def-xml`) and styles (`def-css`), and a note of type Scheme is a library other notes `require`.
- **Documents are queries.** `note-query` is SQL over the vault, and chains. `<transclude note="...">` puts one note's
  page inside another. A dependency table records what each page read, so saving a note rebuilds the pages that
  depend on it.
- **Pages write back.** `<input bind="dose">` is a control that saves a field; `<view field="dose">` shows one; a task
  box clicked in the page ticks `[x]` in the source.
- **Its own markup.** Notes are written in [Rana](../rana), an `@`-markup with tags, tables with formulas and KaTeX
  math. All HTML is written in Rust through one allowlisted writer. Errors are listed with line numbers and never
  block saving.
- **Private by default.** A vault is a SQLCipher file with a passphrase. A note, or a keyring of notes, can be locked
  again with a password of its own. No note leaves the app (to an AI client, a chat or an export) unless its
  `coqui:permissions` field says so.
- **A model on your own computer.** Chats run on llama.cpp through [teke](../teke); the setup reads your GPU and
  memory and offers only models that fit. A chat is a note and its settings are fields. Turned on, a chat can run
  shell commands in macOS's sandbox, and asks before anything that needs your full rights.
- **A REPL that is a note.** `:repl` opens a Scheme session that reads the vault and changes nothing in it; the
  session's log is its note.
- **Notes that come with it.** A journal with a timestamped interstitial log, BibTeX references filled in from the
  PDFs and EPUBs you quote, RSS and Atom feeds whose items become notes, and templates whose titles can be Scheme.
- **An MCP server.** Share chosen notes with an outside AI client, read-only unless you allow writing.

A desktop app: Tauri 2, Rust, and a plain-JS frontend (Vite, CodeMirror 6 with Vim keys and a WYSIWYG mode).

## Using it

- [docs/How to use notes.md](<docs/How to use notes.md>): vaults, notes, writing, links and fields
- [docs/How to use tags.md](<docs/How to use tags.md>): tags, making your own, and styling
- [docs/How to use scripts.md](<docs/How to use scripts.md>): scripts, queries, tables and formatting
- [docs/Hotkeys.md](docs/Hotkeys.md): the keys
- [docs/How to use the REPL.md](<docs/How to use the REPL.md>): the REPL note, a log you type into, and writing notes from it
- [docs/How to share notes with an AI.md](<docs/How to share notes with an AI.md>): sharing notes with an AI client

## Building

Coqui's local chat is built on [teke](../teke), a separate AGPL-licensed engine over llama.cpp, and its
notes are read by [rana](../rana). For now `src-tauri/Cargo.toml` finds both as sibling checkouts, so clone all three
side by side, with those names. [siblings.txt](siblings.txt) has the commit of each that this one was last checked with. You need stable Rust, Node 22, pnpm 10, CMake, a C/C++ toolchain, libclang and
[what Tauri 2 needs on your platform](https://tauri.app/start/prerequisites/).

```
git clone --recurse-submodules <teke-repo-url> teke
git clone <rana-repo-url> rana
git clone <coqui-repo-url> coqui
```

## Run

```
pnpm install
pnpm tauri dev          # the app; dev server on port 1420
cd src-tauri && cargo test
node --test ui/test/
pnpm harness            # the page checks: open localhost:1430/harness/run.html (see ui/harness/README.md)
pnpm grammar            # after editing ui/lang/*.grammar: remake the editor's parsers
```

The first build is slow: dependencies compile optimized (see `Cargo.toml`).

## Scripts

`<script>` runs Scheme ([Steel](https://github.com/mattwparas/steel)) when the page is built.
Each script is sandboxed (no files, no processes, no JavaScript) and limited to 2 seconds.
Its last value is shown: text as text, nodes as a page.

```
<script>
(ul (map %(li (link :to (note-title _))) (note-query :tag "Saiyan")))
</script>
```

- `*self*`, `(note "Title")`, `(field :name)`, `note-title`, `note-tags`, ... read notes.
- `(note-query ...)` queries the vault in SQL, and chains: `(note-query (note-query :tag "a") :field :year 1995)`.
- `(notes->table notes :fields '(:title "Title" :created))` makes a table of notes, and `(format :time "%A %-d %B" v)` writes a time as `strftime` does.
- One function per allowed HTML tag, and `link`. Output is checked when it is built.
- `(def-xml red-text :tag "red" :inline #t :renders %(span :style "color: red" _))` defines
  `<red>` for that note's prose. A defined tag is a block unless `:inline #t`, and `:style '(...)` styles it as `def-css` would.
- `(def-css callout-css :selector ".callout" :style '(:padding "1rem" :border "1px solid blue"))` styles
  what the selector says, written as in CSS (`small`, `.callout`, `ul > li`). A tag from `def-xml` leaves its
  name as a class. The rule is for that note only.
- Dialect on top of Steel: `:name` for keywords, `%(...)` for short functions,
  `def`, and symbols (`lambda` and `λ`, `<=` and `≤`, ...) toggled with Alt, Alt.
- Saving a note rebuilds what depends on it: links a script makes are edges, and a
  dependency table records the notes and queries each page's scripts read.

## Layout

| Path | |
|---|---|
| `src-tauri/src/markup/` | parser, one job per file |
| `src-tauri/src/note.rs` | notes, saving, renames, rendering |
| `src-tauri/src/script.rs`, `html.rs`, `dialect.rs` | Scheme: workers, constructors, reader rewrites |
| `src-tauri/src/query.rs`, `deps.rs` | queries, dependencies |
| `ui/` | the page: editor, view, sidebar |
| `docs/` | the end-user guides: each is a Rana note (the initial notes tagged `Help`), and its `.md` is made from it |
| `design/` | the design documents (`*.design.md`) |
| `MARKUP_SPEC.md` | the language, in full |
| `examples/how-to-write.rana` | the guide note every new vault gets |

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md). Contributions are accepted under the [CLA](CLA.md).
Report security problems as [SECURITY.md](SECURITY.md) says.

## License

Coqui is free software under the [GNU Affero General Public License, version 3 or any later
version](LICENSE) (`AGPL-3.0-or-later`). See [COPYING.md](COPYING.md) for what is covered, the
third-party components and their licenses, and the network-use clause. Coqui ships no model weights;
a model you load keeps its own license.
