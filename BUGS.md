# Bugs

A scrappy tracker. Check the box when it is fixed, and fill in **Fix** and **Test**.

**Severity:** S1 loses data or breaks the app · S2 wrong result · S3 minor.
**Entry:**

```
- [ ] **B-000** Title · S2 · area
  - What:  what you see
  - Why:   the root cause
  - Fix:   what changed, and where (commit)
  - Test:  how it is covered
```

Counts: see the three lists. Newest ids last. UI checks run with `pnpm harness` (see `ui/harness/README.md`); the Rust ones with `cargo test`.

## Open

- [x] **B-020** Font-setting notes skipped when `@:/settings` fails to load · S2 · settings
  - What:  `--font-baseline-size` (and other `--font-*` custom properties) stayed empty on `document.documentElement.style`, leaving note text at the theme default (e.g. `15px`) even when `Baseline Font` had `font.size` set (e.g. `8px`).
  - Why:   `loadSettings()` in `ui/settings.js` awaited `loadFontSettings()` inside the same `try` block *after* `invoke('open_note', { title: '@:/settings' })`, so any failure opening `@:/settings` silently aborted `loadFontSettings()`.
  - Fix:   moved `await loadFontSettings()` before the `open_note` `try/catch` in `ui/settings.js`.
  - Test:  verified `fontVars` in `ui/test/ui.test.mjs` and `pnpm build`.

## Needs a decision

- [ ] **B-018** Cmd+Backspace no longer deletes to the start of a line in text fields · S3 · menu
  - What:  in the editor and in the title and tag boxes the key opens the delete dialog instead.
  - Why:   a menu accelerator is handled before the page sees the key. Chosen on request.
  - Fix:   none yet. Option: move Delete Note to another key.
  - Test:  none.

- [ ] **B-019** A save can wait while up to 100 dependent pages are rebuilt · S3 · deps
  - What:  saving a note many pages depend on pauses for the rebuilds (about 5 ms per script page, so up to about half a second).
  - Why:   the refresh runs in the save, one page at a time.
  - Fix:   none. Option: run it after the save returns.
  - Test:  the ignored `timing` test.

## Fixed

- [x] **B-017** A runaway script kept a core busy until the app exits · S2 · script
  - What:  `(define (f) (f)) (f)` was given up on after 2 seconds, but its thread never stopped.
  - Why:   the interrupt flag Steel 0.8.3 stores (`with_interrupted`) is never read. It has another that is: the engine's thread state controller, which makes the running script fail at its next safepoint. It was missed, and the earlier decision to accept this rested on that mistake.
  - Fix:   the worker hands its controller to the session; at the limit the session interrupts the engine, waits for it to unwind, and lets it go.
  - Test:  `runaway_loop_is_given_up_on`, `a_runaway_script_on_a_reusable_engine_is_stopped_too` (the error says "was stopped", which only happens once the engine has unwound). The process's CPU time stays flat after the script is stopped.

- [x] **B-001** The sidebar stretched the page, and scrolling the note scrolled the sidebar · S2 · ui
  - What:  a long note made the sidebar as tall as the page; the sidebar moved with the note.
  - Why:   the page itself scrolled, and the sidebar was a grid row that grew with the content.
  - Fix:   the page is exactly the window's height, and the note and the sidebar each scroll in their own area. `ui/layout.css`, `ui/note.js` (7246638, de91d3c)
  - Test:  measured in the browser pane; no automated test.

- [x] **B-002** Layout rules broke when a dialog was added to the page · S3 · ui
  - What:  the modeline and message styling moved to the wrong element.
  - Why:   `:last-child` selectors; the dialog became the last child.
  - Fix:   selectors by id. `ui/layout.css` (7246638)
  - Test:  measured in the browser pane.

- [x] **B-003** `*self*` in scripts was stale or blank · S2 · script
  - What:  `(note-title)` returned the wrong note or nothing.
  - Why:   Steel closures keep the global they first saw, so a `*self*` set after the functions were compiled never reached them.
  - Fix:   the prelude, including `*self*`, is defined fresh for each script. `src-tauri/src/script.rs` (de91d3c)
  - Test:  `script::tests::self_is_the_note_in_scope` and `with_no_note_in_scope_self_is_blank`.

- [x] **B-004** Two live script engines corrupted each other · S1 · script
  - What:  parallel pages gave "index out of bounds" and scripts timed out.
  - Why:   engines cloned from one share their compiler's tables.
  - Fix:   a worker never holds more than one live engine; workers are pooled. (a44882a)
  - Test:  the whole suite, repeated; `runaway_loop_is_given_up_on`.

- [x] **B-005** The time struct shadowed the `<span>` constructor · S2 · script
  - What:  `(span ...)` failed with "expected 2 arguments".
  - Why:   the prelude's `(struct span (start end))` replaced the tag function.
  - Fix:   renamed `time-span`. (a44882a)
  - Test:  `script::tests::constructors_build_nodes`.

- [x] **B-006** One script's definitions broke the next script · S1 · script
  - What:  after a script defined `a`, `map` or `+`, later scripts failed; a test failed now and then.
  - Why:   engines cloned from one share their global slots, so a redefinition survives into later clones.
  - Fix:   a script that cannot define a name runs on a reusable engine; any other gets a single-use engine. (f4de8d3) Since then the scripts of one note share one engine by decision, so this holds between notes and pages, not between a note's own scripts.
  - Test:  `one_script_cannot_break_the_next_whatever_it_defines`, `only_a_script_that_cannot_define_a_name_is_judged_pure`.

- [x] **B-007** `:on-cell` handing back the value failed · S2 · script
  - What:  `(lambda (row col data) data)` gave "a true/false value is not content" for a missing field.
  - Why:   the constructors refuse booleans, times and lists as content.
  - Fix:   `#f` is blank, `#t` is `true`, a time is its start text, plain lists are joined. (f4de8d3)
  - Test:  `note::tests::an_on_cell_that_hands_back_the_value_works_for_every_kind_of_value`.

- [x] **B-008** A keyword used as a function gave a message that said nothing · S3 · script
  - What:  `:fields (:title)` gave "Function application not a procedure ... #:title".
  - Why:   Steel's own wording.
  - Fix:   the message says a keyword is not a function and that a list of keywords needs a quote. (84217f9)
  - Test:  `notes_to_table_says_what_is_wrong`.

- [x] **B-009** A deleted built-in note came back · S2 · builtin
  - What:  delete the guide, reopen the vault: it is there again.
  - Why:   built-ins are seeded whenever their id is missing.
  - Fix:   deleting one leaves a mark in `meta` and seeding skips it. (557f3f4)
  - Test:  `builtin::tests::a_deleted_guide_is_not_brought_back`.

- [x] **B-010** Clicking a web link could navigate the window away from the app · S1 · ui
  - What:  a Markdown or `<link to="https://...">` link, left alone, would replace the app with the site.
  - Why:   no click handler for `a[href]`.
  - Fix:   web and mail links open in the default browser; nothing is followed by the window. `ui/links.js`, `ui/note.js` (557f3f4)
  - Test:  `ui.test.mjs` for the address rule; not clicked in the real window.

- [x] **B-011** The delete confirmation waited for an event that may not come · S2 · ui
  - What:  in the browser pane, Delete never happened.
  - Why:   the answer came from the dialog's `close` event, which is not delivered everywhere.
  - Fix:   the answer comes from the buttons; `close` (Esc) is the fallback. `ui/note.js`
  - Test:  `ui/harness` recording: the Delete Note and Delete Vault steps.

- [x] **B-012** A slow render can paint the wrong note · S2 · ui
  - What:  open note A, then B quickly: the page can end up showing A's text under B's title.
  - Why:   `paintView` awaited `render` and wrote the answer into the page without checking it was still the note on show. An older answer could arrive after a newer one.
  - Fix:   a sequence number taken before the call and checked after it; a stale answer is dropped. Same for the sidebar list. `ui/note.js`
  - Test:  `ui/harness` checks (`pnpm harness`, `?suite=checks`): a note that answers 300 ms late, opened just before a fast one, ends on the fast one. Fails with the fix removed.

- [x] **B-013** Menu actions and clicks could interleave · S2 · ui
  - What:  Cmd+N, Delete Note, a sidebar click and a link click could start while another was still saving or loading, so two save-then-switch sequences overlapped.
  - Why:   every handler was an independent async function on shared variables, with no order between them. Only the delete dialogs checked for an open dialog.
  - Fix:   one queue: every entry point (menu, sidebar, link, command line, Esc Esc, Alt Alt, ticks) runs after the previous one has finished. A menu item pressed while a dialog is open is ignored. `ui/note.js`
  - Test:  `ui/harness` checks: two opens at once make their calls in order; menu items fired under an open dialog make no calls. Both fail with the fix removed.

- [x] **B-014** Errors in background calls vanished · S3 · ui
  - What:  a failed sidebar refresh, prettify or menu action showed nothing.
  - Why:   those calls were `void promise()` with no catch, and `refreshSidebar` returned silently on any error, not only "no vault is open".
  - Fix:   the queue shows any error in the message line and carries on; `refreshSidebar` ignores only "no vault is open". `ui/note.js`
  - Test:  `ui/harness` checks: a failing list, a failing save and "no vault is open" each give the expected message, and the next action still runs. The first fails with the fix removed.

- [x] **B-015** A failed Delete Vault left the page working on a vault that was gone · S1 · ui
  - What:  if the file could not be removed, the page stayed open on the old notes but every command failed with "no vault is open".
  - Why:   `delete_vault` closes the session before it removes the file, then returns the error; the UI only returned to the start screen on success.
  - Fix:   after a failure the page asks `status`; when no vault is open it returns to the start screen and shows the error there (`showNote` and `showLogin` take a notice). `ui/note.js`, `main.js`, `login.js`
  - Test:  `ui/harness` checks: vault still open stays with the error; vault closed lands on the start screen with the error. The second fails with the fix removed.

- [x] **B-016** Markdown ordered lists ignored their start number · S3 · markdown
  - What:  `3. three` rendered as `1.`.
  - Why:   the writer's attribute list had no `start`, and `markdown.rs` dropped it.
  - Fix:   `start` allowed, and written when it is not 1. `src-tauri/src/node.rs`, `markdown.rs`
  - Test:  `markdown::tests::commonmark_blocks_and_spans`.
