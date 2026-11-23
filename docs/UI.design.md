# UI: design (draft)

A working document. It records how Coqui's interface is put together, which job each part has, and where the
lines between them fall. Nothing in it is built unless the section says so.

**Status words.** *Built*: it exists. *Decided*: agreed, not built. *Open*: needs an answer.

Last updated 2026-11-19.

## 1. The four layers (Decided)

| Layer | Its job | Not its job |
|---|---|---|
| **Locations** | The app's internal addresses for UIs: where a note takes effect | Being a feature itself. A location only names a place |
| **Notes** | The parameters of a UI: what goes in it and how it is set up | Implementing a UI. A note does not say how one is drawn or how it behaves |
| **Rust** | Implementing each UI: how it is drawn and how it behaves | Deciding what is in a UI. That is what the notes say |
| **Scheme** | Interactivity inside a UI, and reacting to what notes contain | Making new places. A place exists because Rust implements it |

Each layer does its own job and nothing else:

- A new **kind of UI** is new Rust.
- A new **arrangement** of what is already there is a note. It needs no Rust.
- A new **behaviour inside a UI** is Scheme in a note. It needs no Rust.

### The shape of a component (Built, for the sidebar)

A component is four pieces, one for each layer. A tab bar, for example:

| Piece | Layer | For a tab bar |
|---|---|---|
| `locations` | address | where it goes, such as `sidebar.tabs` |
| a note | parameters | which tabs, their icons, their order, how it looks |
| a script in that note | Scheme | the parts made interactive: a badge with a count, a tab shown only when something is true |
| a `CQComponent` | Rust | the contract for this kind of component, and its logic |

**A component is designed in this order**, and each step only builds on the ones before it:

1. **Rust.** The component on its own: its input, its output, its presentation.
2. **Notes.** Which of its parameters a note drives.
3. **Scheme.** Which of its functionality Scheme drives.
4. **Location.** Where it appears. This comes last.

`CQComponent` is a Rust trait, and the boundaries above are kept by it:

```rust
pub trait CQComponent: Sync {
    fn name(&self) -> &'static str;                 // what a note names it by: `component: note-list`
    fn params(&self) -> &'static [&'static str];     // the fields a note may set
    fn draw(&self, cx: &Cx) -> Result<Node, String>; // input → presentation
}
```

- **A component knows nothing of where it appears.** The location is the note's business. The same component can be
  at any number of locations.
- It states the parameters it reads from its note. A note that sets a field the component does not take is told so,
  in the component's place. `coqui:*`, `component`, `locations` and `label` are always allowed.
- What the user can do with it (open a note, open a panel, fold) is said in what it draws, by `data-*` attributes,
  and the page acts on them.
- `Cx` gives it its note and that note's parameters, the vault, its parts and their notes in order, and Scheme
  (`eval`) to run the note's script.
- Whoever implements a component writes its logic inside that one implementation, and registers it once, with a
  line in one list (`COMPONENTS`). The app has no code special to one component.

## 2. Locations (Decided; Built for the sidebar and thumbnails)

A location is a dotted address, read from the general to the specific:

```
chat
editor
sidebar.notes
sidebar.files
sidebar.collapsed
```

There is one sidebar, so its addresses name no side. If a second sidebar comes later, the side is what tells the two
apart:

```
sidebar.left.notes
sidebar.right.inspector
sidebar.right.debug
sidebar.right.webview
```

- **Rust owns the roots.** It has to know how to draw `chat`, `editor` and `sidebar`, and their parts.
- **Charset.** A location is lowercase letters, digits, `-` and `.`. So every location is also a Scheme symbol:
  `'sidebar.notes.reading`. What a person reads, such as "New York", goes in the note's `label`, never in a location.
- **The field.** A note lists its locations in a `locations` field, as plain words separated by spaces:
  `locations: chat editor`. A badly formed location is a one-line message in its place.
- **`locations` replaced `target` everywhere**, thumbnails included. A vault made before this keeps its old
  thumbnail notes with `target`, and they have to be fixed by hand.
- **One location, one component.** Components never stack at a location. A part of a place is a location of its own,
  one level deeper: `sidebar.notes.pinned`, `sidebar.notes.journal`, `sidebar.notes.<whatever>`.
- **The parent orders its parts.** The parent note's `order` field names them, read by the parent's `CQComponent`:

  ```
  locations: sidebar.notes
  order:     pinned today chats
  ```

  A part the field does not name still shows, after the named ones, ordered by name. Reordering is editing one line.
- **Instances.** A note at several locations is one instance at each. Their parameters and script come from the one
  note, so they are shared. Their state (a list folded, the panel open) is each one's own, kept by location.
- **Whose note wins.** A note of your own at a location comes before one the app ships. Two of your own at one
  location is a mistake, and the place says to keep one.

## 3. Notes that fill places

A note says what it is with `coqui:kind`, and where it goes with `locations`.

| Kind | Status | What it is |
|---|---|---|
| `thumbnail` | Built | The preview of a call `@(name ...)`, at `chat` and/or `editor`. Fields: `name`, `show`, `locations` |
| `component` | Built (the sidebar) | A piece of the interface. `component` names its `CQComponent`; its other fields are its parameters, and its text is its script |

The app looks up the notes for a place when that place is drawn. A note of your own counts the same as one the app
ships. The notes the app ships carry `coqui:system = internal`, so the `:system` search finds them.

**A component note is marked in lists (Built).** Wherever notes are listed, a component note shows a puzzle piece
(`ph-puzzle-piece`) instead of its own icon, so a piece of the interface is never mistaken for an ordinary note. Its
`icon` field is not lost: that is the icon of what it draws (the rail, a group's header). Other ways to mark it, such as
showing what it draws when it is opened or gathering component notes in one place, are not decided.

## 4. The line to keep sharp: parameters and Scheme

A component note can carry parameters for its Rust UI (a tag to list, a sort, an icon), or Scheme that reacts and
computes. When a Rust UI lacks a parameter someone needs, Scheme is the outlet. That outlet has to stay real as each UI
is built. Without it, a UI is only as flexible as the parameters Rust thought of. That was the trouble with the first
sidebar (section 5).

In the sidebar the outlet is the list's script: it decides what is listed, and a script that gives a page shows the
page instead.

## 5. The sidebar (Built)

**Before.** One note, `@:/ui/sidebar/notes`, in a language of its own (`all`, `group`). It described nested folders
of note lists, and nothing else. The tab bar (Notes, Files) and the file browser were fixed in JavaScript. It is
retired. A vault made before keeps the note as an ordinary one that nothing reads.

**The proof.** The sidebar was rebuilt as components first, on its own, to prove the design. The chat box, the editor
and the modeline follow only once it holds.

**The sketch.** A thin rail of icons down the left edge, stacked at the top. The note being read takes up almost the
whole window. A fold control sits at the bottom of the rail. The modeline stays along the bottom. The icons are
placeholders.

**The components**, each in the four steps:

| Component | Rust: input → output, presentation | Notes drive | Scheme drives | Location |
|---|---|---|---|---|
| `rail` | the panels (label, icon, location) → open a panel, fold; a column of icons, the fold control at the bottom | `order` (the panels) | nothing yet | `sidebar.collapsed` |
| `note-sections` | its parts, and every note → what its parts do; its lists stacked, with the notes no list shows first | `label`, `icon` (shown on the rail), `order`, `rest` (list the leftover notes; on unless `false`), `exclude-types`, `exclude-tags` (notes with these content types or tags are not leftovers; a panel of their own lists them) | nothing of its own | `sidebar.notes` |
| `note-list` | notes, or a page → open a note, fold the list; a heading that folds, its notes with their icons, the note being read in bold; deeper lists after its notes | `label`, `icon`, `order` | what is listed: `(note-query :tag "pinned")` | `sidebar.notes.pinned`, `sidebar.notes.journal`, … many |
| `files` | folders, through `list_dir` → open a file; where the file browser is put | `label`, `icon` | nothing yet | `sidebar.files` |

The file browser itself is still JavaScript, placed where `files` says. Porting it was outside the proof.

**Shipped notes.** Titled `@:/component/sidebar/<name>`: the rail, Notes, Files, and the lists Pinned, Chats, REPL,
Annotations, References, Journal, Calendars, Media, Templates, and System › Fonts.

**What the page keeps.** The panel open, whether the sidebar is folded, and which lists are folded, by location.
They survive a restart.

**Decided, not built: the Notes panel is one Rana page.** This replaces the many `note-list` notes above, and
`note-sections` goes away. One field, `coqui:component`, replaces both `coqui:kind: component` and `component`. It
names the Rust component the note fills: `coqui:component: sidebar.notes` is the Rust component `SidebarNotes`.
For now a component note has no `locations`: `coqui:component` names the component and the place it appears, so a
component appears in one place. The user's words: "lets see how far we get without locations". Section 2 (and its
"a component knows nothing of where it appears") stands until this is tried.
A shipped component note is kept apart from ordinary notes by the older field, `coqui:system: internal`; it carries no
`coqui:kind`. The title is the note's
name, such as `@:/ui/sidebar/notes`. The note is ordinary Rana:
headings and text arrange the panel, and `@(...)` Scheme produces each list. Whatever the note does not place is left
out, and an empty note leaves the panel blank. Scheme works as Lua does for a host: Rust provides the work where speed
matters, and Scheme calls it and arranges the results.

```
## Annotations
@(scheme that lists the annotations)
```

## 6. Open

- **Thumbnails and `locations`.** See below.

### Open: thumbnails and `locations`

**What a thumbnail is.** A thumbnail is the preview of a call such as `@(image ...)`, shown while the call is being
typed in the chat box or the note editor (`src-tauri/src/thumbnail.rs`). It is a note with these fields:

| Field | Meaning |
|---|---|
| `coqui:kind: thumbnail` | how it is found |
| `name` | the function whose calls it previews (`note`, `image`, `weather`) |
| `show` | `hover` (a tooltip, the default) or `inline` (drawn after the call) |
| `locations` | `chat`, `editor` or both; `chat` if empty; any other word is a mistake |

Its content is a Scheme function, given the call's arguments; what it returns is the preview. `thumbnail::find`
looks the note up by `coqui:kind` and `name`, with a user's note before a shipped one, and then checks that the place
being typed in is among its `locations`. Three thumbnails ship (`src-tauri/src/builtin.rs`, around lines 230-266), all
with `locations: chat editor`. `def-thumbnail` (`script.rs`) makes one with `:locations '(chat editor)`, documented in
`docs/SCRIPTS.md` around line 171.

**The trouble.** Thumbnails and components were built on the same two fields, and components are dropping both:

1. **Components no longer use `coqui:kind` or `locations`** (decided above, not built). A component note has one field,
   `coqui:component: sidebar.notes`, which names the component and its one place. Thumbnails still depend on both
   fields: `coqui:kind` to be found, and `locations` to say where they show.
2. **One thumbnail note covers two places.** All three shipped thumbnails say `chat editor`. Under the component rule,
   one place per note, each would become two notes with the same script.
3. **A thumbnail is not one-per-place.** A component owns a place: one note at `sidebar.notes`. A thumbnail is keyed by
   the function it previews, and many thumbnails share `chat`, one per function. Its `locations` is a filter on
   where it is allowed, not an address it fills. So the component rule does not fit it directly.
4. **The shared code would serve only thumbnails.** `KIND_FIELD`, `LOCATIONS_FIELD`, `locations_of`,
   `parse_locations` and `field_texts` live in `src-tauri/src/component/mod.rs`, and `thumbnail.rs` imports them.
   Once components stop using them, they belong to thumbnails.
5. **Another field change costs users.** `target` was only just renamed `locations`. A vault made before that still
   has thumbnail notes with `target`, fixed by hand. Changing thumbnail fields again would be a second hand fix.

**The choices, for the user to make:**

- **A. Leave thumbnails as they are.** They keep `coqui:kind: thumbnail` and `locations`. Only components change. The
  shared helpers move into `thumbnail.rs`. Vaults are not touched again.
- **B. Thumbnails follow components.** For example `coqui:component: chat.thumbnail` plus `name`, one place per note.
  The shipped thumbnails become six notes, and `def-thumbnail` and `docs/SCRIPTS.md` change. Every vault's thumbnail
  notes need fixing again.
- **C. Decide later**, once the sidebar has been tried without `locations`.

**For whoever takes this over.** The user decides; do not choose for them, and build nothing until they do. Present
one point at a time with concrete examples. Record the decision here in the same turn it is made. Commits carry no
attribution lines.

Two more panels sit on the rail beside Notes, each listing one kind of note: `chats-panel` (`sidebar.chats`: a New chat
action and the chats, newest first) and `library-panel` (`sidebar.library`: the references, each with the annotations
made on it folded under it, and the annotations that name no reference).
