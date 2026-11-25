# Coqui

A desktop notes app. Notes live in an encrypted SQLite file, are written in Rana, a small
markup language, and can compute: a note can run Scheme to read other notes, query
the vault and build parts of its own page.

Tauri 2, Rust, a plain-JS frontend (Vite, CodeMirror 6 with Vim keys).

## Using it

- [docs/NOTES.md](docs/NOTES.md): vaults, notes, writing, links and fields
- [docs/XML.md](docs/XML.md): tags, making your own, and styling
- [docs/SCRIPTS.md](docs/SCRIPTS.md): scripts, queries, tables and formatting
- [docs/HOTKEYS.md](docs/HOTKEYS.md): the keys
- [docs/REPL.md](docs/REPL.md): the REPL note, a log you type into, and writing notes from it
- [docs/MCP.md](docs/MCP.md): sharing notes with an AI client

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

## What it does

- **Vaults.** A scratch vault is in memory. Save it as a SQLCipher file with a
  passphrase (Cmd+S, or `:saveas`). New note: Cmd+N. Delete note: Cmd+Backspace; delete vault: Cmd+Shift+Backspace; both ask first.
- **Notes.** A title, tags, typed fields, and content. Content types are Note
  (the markup), Markdown (shown, and nothing more) and plain text. Titles are unique and exact; links name a title,
  and a rename rewrites every link, including in other notes' fields.
- **Markup.** `@`-markup: headings, quotes, tables, lists with tasks, bold, italic,
  underline, strike, code, and `<tag attr>` tags. The HTML is all written in Rust, through
  one allowlisted HTML writer; only formulas are typeset in the page, by KaTeX. Errors are listed above the page with line numbers
  and never block saving. Built-in tags: `link`, `image`, `code`, `math` (KaTeX), `script`,
  `input`, `view`.
- **Inputs and views.** `<input bind="dose">` is a control for a field of a note;
  changing it saves that field. `<view field="dose">` shows one, with formats.
- **Task boxes.** Clicking one in a page changes `[ ]` to `[x]` in the note.
- **Time.** Time fields are UTC spans; Allen's 13 interval relations are an SQL
  function, `allen()`.
- **Sidebar.** Lists notes; click to open.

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
| `docs/` | the end-user documentation |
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
