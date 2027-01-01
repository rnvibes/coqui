# Smart drop (proposal)

Drop a file anywhere in Coqui and it does the obvious thing for what the file is and where it lands.

**Status (2026-12-21).** The "anywhere else" column is built: a drop on the page imports and opens, routed by kind in
the backend (`drop_plan` in `src-tauri/src/import_text.rs`, `import_dropped` in `import.rs`, the page side in
`ui/import-files.js` and `ui/note.js`), and File ▸ Import takes the same route. Text with no routine of its own is
marked up by the model of new chats (`src-tauri/src/refine.rs`). A dragged DOI link becomes a reference
(`src-tauri/src/citation/doi.rs`), which is part of stage 3. A recording is transcribed
(`src-tauri/src/transcribe.rs`), and is the one kind the editor column is built for. Not built, for the other kinds: the editor column (inserting at the drop
point), the hover label, `ui/smart-drop.js` as the one listener, and the Library zone registering with it.

## Today

| Gesture                                | What happens                                                      |
|----------------------------------------|-------------------------------------------------------------------|
| Drop a PDF or EPUB on the Library zone | a reference is made (`ensure_citation`, `ui/library-add.js`)      |
| Drop a `.bib` or `.nbib` anywhere      | a reference for each entry (`src-tauri/src/citation/entries.rs`)  |
| Drop any file anywhere else            | nothing                                                           |
| Paste an image in the editor           | kept in the vault, `<image note="…"/>` at the cursor              |
| Paste an image outside the editor      | staged as a new image note                                        |
| File ▸ Import                          | `.rana .txt .md .org` become notes, asking about changed ones     |

The importers exist. What is missing is a router from a drop to one of them.

## Behaviour

The rule: **dropping on the text you are writing inserts something there; dropping anywhere else imports and opens.**

| Dropped                      | On the editor, at the drop point  | Anywhere else                          |
|------------------------------|-----------------------------------|----------------------------------------|
| image                        | keep it, insert `<image note/>`   | image note, opened                     |
| `.rana .txt .md .org`        | import, insert `[[Title]]`        | import (same questions as File ▸ Import), opened |
| PDF, EPUB                    | make the reference, insert a link | make the reference, open it            |
| HTML, `.tid`, Office files   | import, insert `[[Title]]`        | import, opened                         |
| recording                    | insert a player, then the transcript under it | note with both, opened |
| `.gguf`                      | model note, insert `[[Title]]`    | model note, opened                     |
| folder                       | refused, with a message           | as File ▸ Import Folder                |
| anything else                | refused, naming the file          | the same                               |

- **Several files:** each is routed by its own kind. In the editor they are inserted one per line. Elsewhere one message
  counts what was imported, skipped and refused, and nothing is opened.
- **Say it before release:** while a file hovers, the target is outlined and a label reads what will happen
  ("Insert image here", "Import 3 files").
- **Library zone:** unchanged, and it wins when the drop lands on it.
- **Refused targets:** locked notes, open dialogs, REPL and chat pages (their composers can come later).
- **The file on disk** is never moved or changed.
- **Undo** removes the inserted text. The imported note stays, as with a pasted image today.

## Build

- `ui/smart-drop.js`: the one listener for `tauri://drag-over`, `drag-drop` and `drag-leave`. A pure
  `route(path, target)` returns the action, so the table above is testable in the harness without dragging.
- `ui/library-add.js` registers its zone with it instead of listening itself.
- `ui/note.js` supplies the targets: the editor position under the pointer (`view.posAtCoords`) and "elsewhere".
- Backend: the existing commands (`import_file`, `import_text_scan`/`_apply`, `ensure_citation`). One small addition is
  expected, to learn whether a path is a folder and which kind a file is, so the page keeps no extension list of its own.

## Stages

1. One file or many, on the editor and elsewhere.
2. The hover label, folders, and the summary for mixed drops.
3. Text and links dragged from a browser (a link becomes a Markdown or Rana link, or fetches the page).

## To check before building

- Which page receives the window's drag events when each vault tab is its own iframe, and whether the pointer position
  needs the frame's offset. Only the active tab may act.
- Whether text dragged from a browser reaches the page at all while Tauri handles file drops. Stage 3 depends on it.

## Decisions to make

1. A text file dropped on the editor: import and **link** to it (proposed), or paste its text inline?
2. Is "smart" this routing by kind and place (proposed), or should it also guess from content (tags, title, citation
   for any file)?
