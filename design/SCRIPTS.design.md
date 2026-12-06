# Scripts: design (draft)

A working document. Nothing in it is built unless the section says so. It records where the
script runtime and its neighbours are going, what is decided, what is only a possibility, and
what is still open. The end-user guide is [How to use scripts](<../docs/How to use scripts.md>).

**Status words.** *Built*: it exists. *Decided*: agreed, not built. *Leaning*: preferred, not
agreed. *Possible*: valuable, noted so it is not lost. *Open*: needs an answer.

Last updated 2026-11-11.

## 1. What we want

- Pages that render fast, and scripts that run quickly.
- Hover on most parts of a note, giving **actionable data**: where a thing came from, what it
  is, what can be done with it.
- Scripts that can react to the user (clicks, hover, focus), and change data safely.
- Provenance: a quote knows its passage, its document, its citation.
- Semantic lookup beside symbolic lookup, usable from scripts, from hover, and from outside
  tools (MCP).
- A vault that stays private, local and consistent.

## 2. Where we are (built)

| Piece | What it is today |
|---|---|
| Engines | The Steel engine, one per note per page build, made when the first script runs. A note's scripts share it, so a `def` in one script is there in the next. Another note has its own |
| Engine copies | Each worker thread builds one engine with the prelude in it (about 70 ms, ahead of time) and runs each note in a copy that is thrown away (about 1 ms; about 4 MB while it lives). A copy shares no names or macros with any other, which Steel's own `clone` does not give: see `src-tauri/vendor/steel-core/COQUI.md`. It does share values that can change, so the prelude holds none, and global scripts run again in every copy. Opening or closing a vault lets every worker go |
| Limits | 2 seconds a script, then the engine is interrupted (Steel's thread state controller) and let go. 50,000 nodes a script |
| Messages | A session talks to its engine over channels: the engine asks for notes, queries and cells, and the session answers from the vault |
| Reads only | Every host function reads. Scripts cannot write to notes |
| Page cache | The page of an included note is kept per open vault. It is dropped on any change to the vault (SQLite's changed-row count), after a minute, or if the note's text changed |
| Dependencies | `note_dep` records the titles and queries a page's scripts read. Saving a note refreshes the pages that depend on it, up to 100, inside the save |
| Writes | Editor save, bound input, task tick: each goes through the write-and-refresh path (`write_note_refreshing`, `refresh_after_write`) behind one connection lock |
| UI | Actions are queued (`enqueue`), so they do not overlap. Stale paints are dropped |

Measured (dev profile, dependencies optimized):

| Case | Time |
|---|---|
| 2,000 lines of prose with marks and links | 17 ms |
| 20 transclusions of a note with a `def-xml`, first build | 17 ms (825 ms before the cache) |
| The same again | 0.3 ms |
| 10 scripts with `def` in one note | 19 ms (389 ms before the shared engine) |
| Chain of 5 different notes, each with a `def-xml` | 185 ms (about 37 ms a note) |
| Saving a note that 100 pages query | about 0.5 s |

## 3. The model

**Decided:** a **transactional core** with **isolated script actors**. Views are computed from
a snapshot, writes are serialized transactions, and scripts run as share-nothing actors with
budgets. This is closest to the Elm and Datomic family for data, and to Erlang for scripts. It
is not a Unix-style model: our resources are notes, not files and byte streams. The Emacs idea
of hooks is kept; its single blocking event loop is not.

Why not the others: processes and files do not match the resources; a cooperative loop would
let one script freeze everything.

### 3.1 Two contexts (decided)

- **Build.** Making a page. **Read-only.** The build engine is not given any write function,
  so it cannot call one. A build only *defines* handlers, never runs them.
- **Handle.** Responding to an event. Read-write, through the writer (3.2).

Enforced by what is registered in the engine, not by convention. This is what removes the
refresh loop: if a build could write, a write would refresh the note, which would rebuild it,
which would write again (the guard in `refresh_after_write` is per call, so nested calls do not
share it).

### 3.2 The writer (decided)

Every change to the vault (editor save, bound input, task tick, handler write, an MCP proposal
that was accepted) is a **command** in one serialized queue. A command says what it expects
to find (compare-and-set, as the task box already does: the backend checks the box is still
where the parser finds it), and returns the new **epoch**.

- A write that changes nothing makes no new epoch and no repaint.
- Today this is a mutex plus convention.

### 3.3 Snapshots (leaning)

A build reads at one epoch (a SQLite read transaction held across the build), so it never sees a
half-updated vault. The page cache's validity is the epoch, as it is now (the changed-row count).
**Open:** one epoch for a page and everything it includes, or each included note at its own.

### 3.4 Time (leaning)

- Keep the 2 second limit per script. Add a **page budget** and a **cancel handle**, so a
  superseded build stops. The interrupt we have is the mechanism.
- Priority classes: foreground build, then refresh, then background (labels first).
- **Possible:** Steel's controller also has `suspend`, `pause_for_safepoint` and `resume`. That
  could allow true time-slicing: pause a long script, run others, resume. Untested.

### 3.5 Actors (leaning)

- A note being shown keeps a **page actor**: one long-lived engine with the note's definitions
  loaded, receiving events as messages. It restarts when what it depends on changes. Handlers
  then cost about a millisecond instead of an engine build (10–40 ms).
- A script that fails or runs away is stopped and the actor is restarted (let it crash).
- Engines stay share-nothing; the vault is the only shared state, reached by messages.

### 3.6 Three kinds of state (leaning)

| Kind | Lives | Versioned | Examples |
|---|---|---|---|
| **Ephemeral** | in the page actor, lost when the note closes | no | is the pointer over this; an expanded flag |
| **Volatile** | in the vault, last write wins | **no: exempt from epoch stamping and revisions** | a click counter, a "last seen" time |
| **Versioned** | in the vault, with history | yes | notes, fields, titles |

**Volatile data is exempt from stamping on purpose.** A counter that bumped the epoch on every
click would clear the page cache each time, make a revision each time, refresh dependents, and
leave millions of copies of a number. Volatile values do not bump `modified`, do not make
revisions, do not advance the change counter that invalidates caches, and are not embedded.
They are marked by a flag on the field, or a reserved namespace (**open:** which).
**Open:** how a page that reads a volatile value is invalidated (per key, or never cached).

## 4. Events and hooks

### 4.1 `def-xml` options (leaning)

```
(def-xml callout
  :tag "callout"
  :style '(...)                       ; built: the rule for .callout
  :mode 'inline                       ; replaces :inline #t (see below)
  :click (lambda (ev) (inc (field :callout-click-count)))
  :hover (lambda (ev) ...)            ; hooks: click, hover, leave, focus, blur, ...
  :renders ...)
```

- **Handlers are per tag, not per element.** A handler is defined once, in `def-xml`, so its
  identity is the tag, the event and the note that defined it. The build writes only a constant
  marker (`data-on-click="callout"`), stamped with the defining note's id, as task boxes are
  with `data-task-note`. Nothing about the lambda has to survive the build.
- **Click path.** The page catches the event (one delegated listener), sends the marker and a
  small payload to Rust; the page actor (or a rebuilt engine) calls the handler in the handle
  context; its writes go through the writer; the page repaints.
- **`ev`** is small and typed: the tag's attributes, the key and modifiers, nothing the page
  cannot already see. **Open:** the accessor names.
- **`inc` and `set-field` (leaning).** `(set-field :name value :note n)`, `:note` defaulting to
  `*self*`, mirrors `(field :name :note n)`. `inc` is a macro that takes a place:
  `(inc (field :x))` becomes `(set-field :x (+ (field :x) 1))`, and on a variable becomes
  `set!`. Neither exists. `set!` cannot take `(field …)`: its target must be a name.
- **`:mode` (open).** Replaces `:inline #t` as the one statement of layout: it decides the
  element (`span` or `div`) and whether a paragraph is split. `display: inline-block` is still
  inline-level, so it does not split one. **Open:** does `:mode` win over a `display` in the
  style, and is `:inline #t` kept as an alias. The layout is read from the text before scripts
  run (a prescan), so `:mode` has to be readable there.
- **Per-instance state (open).** `(field …)` is per note, so five callouts share one counter.
  Per instance needs an instance id in the event.

### 4.2 Hover is not like click (decided)

A hover or focus handler that writes and then repaints can loop *in the UI*: the repaint
replaces the element under the pointer, the browser fires a fresh hover, the handler writes
again. Focus and blur do the same (a repaint drops focus). A click does not, because nothing
re-fires it. Rules:

1. **A write that changes nothing does nothing** (no epoch, no repaint).
2. **Repaint by patching, not replacing.** A morphing library keeps element identity, so hover
   and focus survive.
3. **Two kinds of hook.** *Discrete* (click, dblclick, focus, blur) go through the normal queue.
   *Continuous* (hover enter and leave, move) are throttled and coalesced, and are read-only or
   ephemeral by default.
4. **Hover styling needs no handler.** `def-css` already takes `:hover` as a selector.

**Open:** which hooks in the first version (leaning: click, focus, blur, hover enter and leave;
`active` is the CSS `:active`).

## 5. The hover protocol (leaning)

Hover on most parts of a note, with actionable data, from one delegated listener.

- **Identity.** The renderer knows each node's source span (it does for links). Elements carry a
  small `data-` id or span, so the page can say what is under the pointer without per-element
  handlers.
- **Tiers, by cost.**
  1. **Static.** The answer is in the element's own attributes (a link target, a field name, a
     time's span). Instant, no round trip.
  2. **Rust lookup.** A `invoke` returns something computed (a preview of a linked note, a
     backlink count, a field's kind). A few milliseconds, cacheable.
  3. **Script hook.** The tag's `:hover` lambda in the page actor, under a small budget,
     throttled, cancelled when the pointer leaves.
- **The payload** is *refs, plus action ids, plus context*. It does not depend on the front end.
- **Actions** are things like: open the linked note, jump to the source in the editor, edit a
  field in place, show the citation, open a PDF at a passage.
- **A router chooses among the actions.** A plain rule table (type to default action) is enough
  first. A model-based scorer (JEV) can replace it without changing the payload shape. On
  command (a key on the hovered element), the router's choice runs.
- **Open:** does hover also work in the editor (that part is CodeMirror's side); what a `:hover`
  hook may return (a popover of nodes, or only data).

## 6. Provenance and quotes (possible)

The idea: a PDF is a book; you highlight passages and extract them into a note; the note has
BibTeX data behind it; mouse over quoted text and see its lineage, and open the document at the
passage. None of this exists (no file storage, no PDF viewer).

### 6.1 Entities

| Entity | Is | Notes |
|---|---|---|
| **Document** | the PDF, with a content hash | stored in the vault, or referenced by path (open) |
| **Citation** | the BibTeX record | could be an ordinary note with fields (`author`, `title`, `year`, …), so links, renames and `note-query` work. A document points to one citation; a citation may cover several editions |
| **Passage** | an anchor inside a document | page, character range or rectangles, and a hash of its text for re-finding |
| **Quote** | a span in a note taken from a passage | many quotes to one passage; many passages to one document |

The lineage of a quote is quote, passage, document, citation: a short join. A modest vocabulary
borrowed from W3C PROV (entity, activity, agent; *derived-from*, *quoted-from*) keeps this
general, so the same shape covers an extracted summary or an agent's note.

### 6.2 In Rana

A tag with a reference, for example `<quote src="passage-id">…</quote>`. The text is an editable
copy; the reference is separate metadata. The existing edge table links note to note; this needs
edges from a **span in a note** to a passage, so "what else quotes this passage" is a backlink.

### 6.3 A first slice with no PDF

`<quote cite="mccarthy1985" page="112">`, whose hover shows the citation note's fields and a link
to it. It uses only notes, fields and links. Documents and passages can come later without
changing the tag. This is the first thing to try.

### 6.4 The hard parts, outside hover

- **Extraction.** PDF text has columns, hyphenation and odd order; scanned books need OCR.
- **The viewer.** PDF.js in the web view gives a text layer and selection and is the realistic
  route. A native Rust renderer would give page images but no ready selection. JavaScript again,
  in one isolated component.
- **File storage** in the vault: the Files tab's job, not built.
- **BibTeX parsing.** Parsers exist in Rust.

**Open:** is quoted text an editable *copy with a reference* (it can drift from the source) or a
*live read-only transclusion of the passage* (always faithful, not editable). Is the PDF inside
the vault (portable and encrypted, but large) or outside (small, but breaks if the file moves).

## 7. Semantic lookup (possible)

Notes are embedded as vectors, in a format chosen to strengthen what the author calls **semantic
attractors** during lookup. **Open:** the author's description of the attractors and of the format.

- **Derived data.** The index is computed from notes, like the page cache. It is stamped with the
  epoch it was built at, **and** the model and the format version, so the same query does not give
  different answers on different days. Volatile fields (3.6) are exempt from stamping and are not
  embedded.
- **Built in the background** by an indexing actor behind the writer. It trails the vault a little:
  a query reads "the index as of epoch N", which keeps builds read-only and consistent but is
  eventually consistent, and the API should say so.
- **The format** is the text a chunk is embedded from. Rana's structure helps: the headings path,
  tags, fields, and a quote's lineage can all go in.
- **In scripts and hover.** `note-query` is the symbolic path. A semantic path beside it
  (`:near "text"`, or a similar-to-this-note call) lets scripts and hover use both. A query over
  the whole index depends on the whole index, so invalidation is coarse.
- **JEV** takes a context (the hovered thing, the current note, a selection) and scores actions or
  notes. The same embeddings can rank its candidates.
- **Privacy.** The vault is encrypted and local. Embeddings from an outside service send note text
  away; a local model keeps the promise. A vector store inside the encrypted database would keep
  the index encrypted too. Check that a vector extension works with SQLCipher before relying on it.

**Open:** local model or outside service; the unit embedded (a whole note, a block, a quote with
its lineage).

## 8. MCP and access (possible)

An outside agent is a new kind of **principal**. This moves the capability system, which was
deferred, closer: "own note only" is enough for scripts, not for an agent.

- **Selective access, by selector.** Each model or client is granted a *selector* of notes: a tag,
  a field, or any query. A cloud model sees the public notes; a local model sees all of them or a
  subset. The selector is the same plain-data `Query` the scripts use (`query.rs`), stored as the
  principal's policy. Reads may be granted separately from writes.
- **Enforced at the vault boundary.** Every tool call is compiled with the policy query as an
  extra condition, so it cannot be bypassed by a model's choice of words. Semantic search must
  **filter before it ranks**: filtering afterwards leaks through the ranking and the counts.
- **Leak paths to close.** A public note that links to a private one shows its title. A public
  note that transcludes a private one would show its content: access is checked per *source note*
  as it is resolved, not only for the note at the top. A citation or a quote's lineage can expose
  a private document. Backlinks and counts expose titles.
- **Writes are proposals.** They are staged and accepted by the user, then go through the writer.
- **Notes written by an agent arrive inert**: marked with provenance (which agent, which model,
  when), and their scripts do not run until the user trusts them (this is the "provenance-gated
  execution" idea).
- **Policies are system notes the agent cannot write**, so it cannot widen its own access.
- **An audit trail** of every read and write by a principal (who, what selector, when), kept as
  volatile, append-only data.
- **Note content going into a model is untrusted input.** A note can contain instructions aimed
  at the agent.

**Open:** read-only first, with writes as proposals later (leaning yes). How policies are written
(a field on a system note, a script).

## 9. System notes (possible)

A built-in note such as `coqui-xml-defs` was considered for defining the formatting tags. It was
decided against for that: **`em`, `strong`, `small`, `mark`, `sub`, `sup`, `del` and `ins` are
built-in Rust tags** (built), for speed. System notes remain a candidate home for global
definitions, global style rules and access policies. The names `coqui:global-script-decl` and
`coqui:global-style-decl` are reserved ideas; neither is built. A `coqui:` prefix would be
reserved in titles and fields.

## 10. The front-end boundary

- **Decided:** stay in the web view. Rana's output is HTML and CSS (`def-css`, `@scope`, KaTeX), and
  the web view is the engine that draws it. Leaving it means replacing that engine along with the
  editor.
- **Decided:** keep CodeMirror with Vim keys and the Lezer grammars. An all-Rust editor and UI was
  weighed and not chosen: the editor is a long tail (registers, text objects, IME, accessibility,
  undo) and the payoff is small.
- **Leaning:** make the contract framework-independent. Events are messages (a handler id and a
  small payload). Replies are HTML to patch in, or later a `Node` tree. The `Node` tree already
  exists in Rust and the HTML writer renders it; sending it as data would also let a component
  front end (Leptos, Svelte) render it with keyed identity.
- **Open:** whether to ship nodes as data. Leptos or Svelte can be chosen when that is real,
  ideally after a small spike of each.
- Not needed for hover: a UI framework. Patching (a morphing library) and one delegated listener
  cover it.

## 11. Deferred

Separate processes for scripts; suspend-and-resume time-slicing (3.4); a full capability system
(a hook is enough until MCP); memory quotas beyond the node cap; a native renderer; Leptos.

## 12. Optimizations (not built)

- **One cloned engine for a whole refresh.** Saving a note refreshes every page that depends on it
  (up to 100), each cloning its own engine: about 5 ms a page, about 0.5 s for 100, inside the
  save (B-019). One engine cloned once for the whole refresh, with each page's scripts run in
  turn, should cut most of it. Each page still needs its own session.
- **Build the engines for different notes in parallel.** A page that includes several notes that
  define something needs an engine for each, and one is kept ready, so they are built one after
  another: about 37 ms a note. The included notes are known from the text before scripts run, so
  their engines could be started together.
- **Data-only definitions need no engine.** A `def-xml` with no `:renders` lambda is data (tag,
  layout, style), and Rust could read it without running Scheme. The risk is the text reader and
  the evaluator disagreeing on an odd form.

## 13. Open questions

1. One snapshot epoch for a page and all it includes, or one per included note? (3.3)
2. Volatile data: a field flag or a reserved namespace; how readers are invalidated. (3.6)
3. Accessor names on `ev`, and which hooks in the first version. (4.1, 4.2)
4. `:mode`: does it win over a `display` in the style; is `:inline #t` kept. (4.1)
5. Per-instance state for tags used several times. (4.1)
6. Can a `:hover` hook return nodes, or only data. (5)
7. Quoted text: copy with a reference, or a live transclusion. (6)
8. PDF inside or outside the vault. (6)
9. Embeddings: local or outside; the unit embedded; the author's definition of semantic
   attractors and the embedding format. (7)
10. How access policies are written and stored. (8)
11. Does hover also work in the editor. (5)
12. Ship nodes as data to the page. (10)

## 14. Decision log

| Date | Decision |
|---|---|
| 2026-11-11 | Model: transactional core with isolated script actors, leaning to actors |
| 2026-11-11 | Builds are read-only; writes only in handlers, through one serialized writer with compare-and-set |
| 2026-11-11 | Formatting tags are built in, not defined by a system note |
| 2026-11-11 | Stay in the web view; keep CodeMirror and the Lezer grammars; not an all-Rust UI |
| 2026-11-11 | Volatile data is exempt from epoch stamping, revisions and embedding |
| 2026-11-11 | MCP access is selective, by a selector of notes per principal (tag, field or any query) |
| 2026-11-11 | Everything else here is deferred until the open questions are answered |

## 15. Calendar seam (built-in vs. template view)

`vnd.note-calendar` (`src-tauri/src/calendar.rs`, `ui/calendar.js`) is currently a native built-in rather than a `def-xml` / `<script>` template view because three capabilities are not yet exposed to Scheme:

1. **Ephemeral, interactive pagination:** `def-xml` has no `:click` handlers or page-actor state yet (sections 3.5, 4.1), so `Month` / `Week` / `Day` switching, `‹` / `Today` / `›` stepping, and day drill-down without mutating the note require `ui/calendar.js` + `render_calendar`.
2. **Recurrence expansion:** `TimePoint::occurrences_between` (`src-tauri/src/temporal.rs`) is not exposed to Scheme scripts.
3. **In-place scoped `<view>` rendering:** `view_content_block` (`src-tauri/src/markup/show.rs`) resolves each event note in its own scope with interactive `data-task-note` checkboxes; Scheme's `notes->table` / `__cell` only renders individual fields.

Once those three primitives are available in Scheme, the calendar grid/layout can move into a template view while keeping the temporal/query engine in Rust.
