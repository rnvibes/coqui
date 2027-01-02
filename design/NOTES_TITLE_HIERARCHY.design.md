# Notes: title hierarchy

Behavioral specification and acceptance criteria, 2026-12-03. Implemented in the Notes panel and its temporary stage.

## Scope

This change belongs to Notes Sidebar > Notes tab, in the filter above the note list. The filter is by title; there is
no mode to choose. Delimiter toggle buttons occupy the next row, in a group labelled Title, one row of them: `/`, `\`,
`-` and `:`. Pressing one turns on the title projection, split at that mark (and turns off any other); pressing the one
that is on restores the flat list. `/` is on until something else is picked; the flat list, once picked, is kept. Other projections, by tag for one, would be groups of their own beside it.
The Search and Index tabs retain their behavior.

The delimiter controls presentation. The query text controls membership. The notes remain a flat collection in the
vault: projecting a hierarchy does not rename, move, tag, clone, or save any note.

| Delimiter | Query text | Presentation |
|---|---|---|
| None | Empty | All eligible notes, flat |
| None | Present | Matching notes, flat |
| Selected | Empty | All eligible notes, hierarchical |
| Selected | Present | Matching notes, hierarchical, with ancestors for context |

Clearing the text retains the selected delimiter and therefore retains the hierarchy. Removing the delimiter returns
to a flat list. This supersedes the earlier suggestion that clearing text resets the list to alphabetical order.
Modified is the default ordering, with an ascending/descending control; the particular icons and placement remain
presentation decisions. Existing note visibility rules continue to apply.

A pasted image has no name of its own, so it is titled to fit the default: `Pasted/2027-01-02/14-30-12.png`, a branch for
pasted images with one for each day (`pasted_title` in `src-tauri/src/import.rs`). Images pasted before keep their titles.

## Nodes and navigation

Title mode offers a literal delimiter: `/`, `\`, `-`, or `:`. A title such as
`Projects/Coqui/UI Complaints`, with `/` selected, contributes these nodes:

```text
Projects
  Coqui
    UI Complaints
```

Each node retains its complete title prefix as its identity. `Projects/Coqui` and `Personal/Coqui` are separate nodes
even though their displayed final segment is the same. Notes without the selected delimiter appear at the root.
Whitespace around a delimiter is spacing, not part of a group's name: with `-` selected, `Coqui source - a` belongs to
the node `Coqui source`, which is the saved `Coqui source` note when one exists and an implicit group otherwise.

An exact title match to an eligible saved note makes the node a real note. Otherwise it is an implicit group. Resolve
real parents against the eligible notes before text filtering: a parent need not match the text to remain a real note.
Only matching descendants are projected; opening a real parent does not broaden the sidebar query.

- Clicking a real node's label opens its saved note, whether or not it has children.
- Clicking an implicit node's label displays a generated child index in the main content pane.
- A separate disclosure control expands or collapses children without opening content.
- Creating a real parent does not rename or otherwise change its descendants.
- Renaming a real note while a delimiter is selected renames its descendants the same way: their titles take the new
  prefix and keep the rest as it was. Locked notes, and children whose new title is already taken, are left as they
  are and named in the message. Renaming a note to a title under its own (`A` to `A/B`) is not
  a move of the branch: `A/C` stays `A/C`. With no delimiter selected, a rename touches no other note's title.
- With `/` or `-` selected, titles are written one way around the delimiter, as Settings > Sidebar > Notes tree says:
  tight (`a/b`, the default) or spaced (`a / b`). A title is cleaned when it is saved. Picking the delimiter, or the
  spacing, asks once with the count and a few examples, then renames every title that is not clean; links to them are
  rewritten as by any rename. A `-` with no space on either side is part of a word or a date, not a delimiter. Left
  alone: the app's own notes (`@:/...`, `builtin:`), locked notes, images, titles cleaning would give an empty part
  (`a//b`, `https://...`), notes whose clean title is taken, and the open note while it has unsaved changes.

For example, these saved notes exist:

```text
Projects/Coqui
Projects/Coqui/UI Complaints
Projects/Coqui/Memory Issues
Projects/Coqui/Marketing Goals
```

Filtering for `Complaints` with `/` selected gives:

```text
Projects                 (implicit)
  Coqui                  (real: Projects/Coqui)
    UI Complaints        (matching note)
```

Clicking Coqui opens `Projects/Coqui`. Its own title did not match `Complaints`, but it is the real note at that node.

## Generated child indexes

If `Projects/Coqui` does not exist, clicking its node displays a temporary index titled `Projects/Coqui`. With no text
filter and the three child notes above, its links are equivalent to:

```text
- [[UI Complaints|Projects/Coqui/UI Complaints]]
- [[Memory Issues|Projects/Coqui/Memory Issues]]
- [[Marketing Goals|Projects/Coqui/Marketing Goals]]
```

The example specifies link labels and targets, not ordering. Ordering follows the Modified rules below.
Indexes list immediate projected children; an implicit child opens its own generated index under the same projection.

This is a query-scoped virtual note: displayed content without a saved note record. Its lifetime follows the active
projection, including delimiter selection, query text, and the eligible result set. Browsing never persists it.
A visible Create note action starts the existing draft flow at the exact prefix title. Saving is explicit. Once saved,
that node opens the real note. Do not clone or overwrite an existing parent to display a generated index.

## Ordering and lifecycle defaults

These are implementation defaults recommended during planning, rather than additional user requirements:

- Order siblings by Modified, descending initially. A real node uses its note's Modified timestamp. An implicit group
  uses the newest Modified timestamp among its matching descendants. Ascending reverses the timestamp order; equal
  timestamps use full title and then stable identity as deterministic tie breakers.
- Apply the same ordering to the flat list and generated indexes. Clearing text changes membership, not sort direction.
- Rebuild a displayed virtual index when its projection changes. If its prefix disappears, or the delimiter is removed,
  dismiss that virtual view and restore the underlying note. Do not dismiss unrelated stage content or an opened real note.
- If a real note is created at a displayed implicit prefix, resolve that node to the saved note on refresh.
- Preserve expansion and focus for surviving nodes when results refresh. Identify expansion state by delimiter and full
  prefix so it cannot collide with the Index tab's fold state.
- Reuse the Notes tab's existing case-insensitive substring matching over titles and labels. Preserve exact original
  titles for identity and navigation; case-insensitive matching does not merge distinct title prefixes.
- Treat the delimiter literally, never as a regular expression. Leading, trailing, or repeated delimiters produce
  `(empty segment)` labels with distinct, exact prefix identities. Untitled notes retain their ordinary display labels.
  Locked notes stay atomic and masked rather than contributing revealing prefix groups.
- Keyboard access must cover selection, opening, expansion and collapse. Native controls remain operable, and query
  updates must not steal focus from the text input. Exact Vim aliases can follow existing conventions during integration.

## Acceptance examples

1. **Presentation follows the delimiter.** With no delimiter, entering `Complaints` filters the flat list. Selecting `/`
   projects those results into a tree. Clearing the text expands membership while retaining the tree. Selecting None
   restores the flat list, without renaming or saving any notes.
2. **Missing ancestors are useful.** With only the three child notes saved, `Projects` and `Projects/Coqui` are implicit.
   Clicking Coqui displays links to the three children. Clicking UI Complaints opens its saved note.
3. **Real ancestors take precedence.** Add a saved `Projects/Coqui` note, then filter for `Complaints`. Coqui remains a
   real node and opens that note. Its disclosure control independently expands the one matching child.
4. **Different prefixes stay separate.** Add `Personal/Coqui/UI Complaints`. Filtering for `Complaints` shows both
   branches. Their Coqui nodes and UI Complaints links navigate to their respective complete titles.
5. **Ordering is deterministic.** Give UI Complaints, Memory Issues, and Marketing Goals distinct Modified timestamps.
   Descending lists newest first; ascending lists oldest first. An implicit Coqui group's timestamp is the newest
   matching descendant's timestamp. Equal timestamps retain deterministic ordering across refreshes.
6. **Virtual content follows the projection.** Open the implicit Coqui index, then filter for `Complaints`: its index
   contains only UI Complaints. Clear the text: all three return. Remove `/`: the virtual index is dismissed. A real
   note opened from the tree is not dismissed by these projection changes.
7. **Persistence is deliberate.** Opening, expanding, filtering, changing direction, and dismissing generated indexes
   leave the saved note set unchanged. Create note starts a draft named `Projects/Coqui`; leaving it untouched does not
   save it. Explicitly saving authored content creates the parent, whose node subsequently opens that saved content.
8. **Refresh respects current state.** Rename, create, or delete a matching note while the projection is active. The
   sidebar and an open virtual index update consistently. A surviving branch retains expansion; stale asynchronous
   results cannot replace newer query results.
9. **Input and navigation remain usable.** Operate the controls and tree using the keyboard. Typing continues in the
   filter through refreshes; expansion does not open a note, and opening a label does not implicitly toggle expansion.
10. **Existing boundaries hold.** Hidden/system/locked-note behavior follows existing eligibility and display rules.
    Search and Index retain their independent behavior. Generated views do not appear as notes through MCP, export,
    ordinary search, or future synchronization.

## Implementation seams observed

- `ui/notes-panel.js`: the Notes tab already caches eligible note summaries and filters them in memory. Its Index tab
  provides existing collapsible-tree presentation, with different tag-based membership semantics.
- `src-tauri/src/notes_panel.rs`: returns the summaries, timestamps, and visibility-filtered collection used by Notes.
- `ui/stage.js`: `showPanel` displays temporary content while preserving the underlying note; `close` restores it.
- `ui/note.js`: missing-link drafts already carry a promised title and remain unsaved while untouched.
- `ui/sidebar.js`: owns persisted Notes panel preferences and provides the connection to the main content stage.

Prefer these seams over introducing a new content type, temporary database records, or a new dependency. The projection
can initially be a pure function beside its frontend caller. If multiple consumers later need it, consider a Rust model
at that point. Generated HTML must follow CONTRIBUTING.md's Rust allowlisted-writer convention; frontend integration can
reuse existing DOM components without constructing HTML strings.

`ui/title-tree.js` contains the pure projection. `ui/test/title-tree.test.mjs` tests membership, parent resolution,
ordering, identity, literal delimiters, empty segments, and atomic locked notes. The browser harness's `title-tree` suite
exercises the real sidebar, stage, keyboard navigation, refresh, and draft/save flows with an in-memory backend.
