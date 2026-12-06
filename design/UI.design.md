# UI: design

How Coqui's interface is put together. Last updated 2026-11-28.

## Decided (28 November 2026): the interface is the app's own

The interface is not configured with notes. The user's words: "I don't want to sit here and reason twice everytime a
feature comes up: A. how to implement feature in UI, B. how to make it compatible with user configurable subset of
Coqui." And: "we may revisit the idea of self-configuring ui's at some later date but for now I want stability and
polish."

So every part of the interface is built in code, and a feature is built once:

- **The rail and its panels** are fixed. Notes, Chats, Library, Files, Calendar, REPL, Browser at the top, Settings (a
  gear) at the foot above the fold control (`ui/sidebar.js`, `PANELS`).
- **Notes and Settings** are drawn by the page (`ui/notes-panel.js`, `ui/settings-panel.js`). The other panels, and the
  calendar's main page, are drawn by Rust components (`src-tauri/src/component/`); `PLACES` in `component/mod.rs` says
  which component is at each place, and what it is given there. There are no component notes.
- **Settings** is a menu in the sidebar, and the page picked in it is shown where the note was, as the calendar's is:
  Appearance (Theme, Palette, Fonts, Sidebar) and Chat (New chats, Models, and a page for each model). Theme, Palette
  and Fonts show a piece of a note beside their controls, drawn with the note's own rules. A section is added when there
  is something to set in it, not before.
- **Themes** are palettes and fonts (`ui/themes.js`, 21 of them), applied as custom properties over one stylesheet
  every theme shares (`ui/theme-base.css`). There are no theme notes, and the brutalist themes are gone.
- **Thumbnails**, the previews of a call such as `@(image ...)` while it is typed, are a table in code
  (`THUMBNAILS` in `src-tauri/src/thumbnail.rs`). `def-thumbnail` is gone.
- **What the app makes** (a REPL, a day of the journal, an event, a feed, a reference, an annotation) starts from a
  prefab in code (`PREFABS` in `src-tauri/src/builtin.rs`). A template note of the user's still works for notes the
  user makes from it (`:new`); the app never reads one to decide what it makes.

## Where settings are kept

Settings are fields on one note the app keeps for itself, `@:/settings` (id `builtin:settings`). It is never listed in
the Notes panel, never found by search, and is changed only in the Settings panel; a SQL query over the vault reads it.

| Field | Holds |
|---|---|
| `theme` | the theme picked, by id (`folio`, `nord`) |
| `color.<token>` | each color of the palette: `color.accent` (Primary), `color.bg-surface` (Background), and so on |
| `font.<role>.<setting>` | each font: role `system` (Interface), `baseline` (Reading) or `mono` (Code); setting `family`, `size`, `line-height`, `letter-spacing`, `weight`, `smoothing` (Code only) |
| `ui.sidebar-icon-size`, `ui.aurora`, `ui.aurora-speed`, `ui.aurora-width` | the rail's icons, and the aurora of a dark theme |

Picking a theme copies all its colors and fonts onto the note; changing one after that changes that field only. A field
the note lacks is the theme's. What new chats start as is the second note the app keeps for itself,
`@:/template/chat` (id `builtin:template-chat`).

## Models

A model is a note too, one with a `model-file` field, made by the model setup from the file's header. Like the two
above it is the app's own: it is not listed in the Notes panel, nor found by search, nor in a table of contents
(`builtin::internal_ids`). Settings ▸ Chat is where both are changed (`ui/settings-models.js`): what new chats start
with (New chats: model, thinking, context window, max tokens, system prompt), and for each model what its header says, the fields
the app reads (name, path, projector, context window, max tokens, sampling, when it loads and unloads), Load or Unload,
and Remove, which leaves its file alone. A field the app does not read is kept as it is, and not shown; there is no
editor of free fields and no way to open the note. A chat is the user's own note, and its fields still set it.

## A new vault, and an older one

A new vault holds the three guides, "How to write a note", "How to write scheme" and "Common gotchas", and nothing else it lists.

An older vault holds the notes the app used to ship to configure itself: themes, fonts, panels, thumbnails, templates
and the Settings page. When it is opened (`builtin::retire`), those still as shipped are deleted: a note is as shipped
when it was never saved after it was seeded, or its text is the shipped text (`RETIRED` keeps each one's SHA-256). One
that was edited is kept as an ordinary note, titled without `@:/` (`@:/ui/styles/nord` becomes `ui/styles/nord`), and
the page says which were kept, once. The fonts chosen on the old font notes, and the old Settings note's fields, move
onto the settings note.

## What the page keeps

The panel open, whether the sidebar is folded, which lists are folded, and the Notes panel's view, order, whether it
shows the app's own notes, and the branches of a table of contents folded. They survive a restart.

## The Notes panel

The Title-mode hierarchy in the Notes tab is specified in
[Notes: title hierarchy](NOTES_TITLE_HIERARCHY.design.md), including examples and acceptance criteria.

Three tabs at the top of the sidebar (`ui/notes-panel.js`):

- **Notes**: eligible notes (excluding chats, REPLs, annotations, references, and the app's own notes unless asked for), with an explicit Title mode, instant title filtering, and sorting (modified, title, created; ascending or descending). A literal title delimiter optionally projects results into a collapsible hierarchy. Real parents open their notes; implicit parents open temporary child indexes with an explicit Create note action. Clearing text keeps the hierarchy; selecting Flat list removes it. Locked notes remain atomic and masked.
- **Search**: combo search combining full-text FTS5 (`src-tauri/src/search.rs`) with structured query conditions (`src-tauri/src/query.rs`), saved searches (`app_data` namespace `search.saved`), and selectable results paired with a main-area workspace (`ui/search-workspace.js`, `src-tauri/src/batch.rs`) for batch title operations (with automatic relinking), tag operations, field operations, find & replace, bulk create/delete, Inspect (review and edit fields, tags, and content in one place), and Log (real notes tagged `operation-log`).
- **Index**: tag-hierarchy view where selecting a tag renders a collapsible recursive table of contents based on tag hierarchy (notes tagged with the chosen tag, and recursively notes tagged with each child's title, with cycle protection and persisted fold state).
