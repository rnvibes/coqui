# Page harness

Runs the real `ui/` in any browser, with the backend and the Tauri calls faked in memory, so the page's own
behaviour can be checked without the app. Dev only; nothing here is built or shipped.

```
pnpm harness
```

Then open one of:

- `http://localhost:1430/harness/run.html?suite=checks`: the checks for known page bugs, pass or fail
- `http://localhost:1430/harness/run.html?suite=landing&landing=journal`: the window opens on today's journal and turns to the next day's at midnight, leaving no untouched day behind (the other suites start blank)
- `http://localhost:1430/harness/run.html?suite=title-tree`: Notes title projection, temporary indexes, keyboard navigation, and deliberate creation
- `http://localhost:1430/harness/run.html?suite=recording`: 24 steps through the everyday flows, compared with `expected.json`

- `http://localhost:1430/harness/run.html?suite=wysiwyg`: WYSIWYG mode, the list keys and Scheme mode (see `docs/How WYSIWYG mode works.rana`)
- `http://localhost:1430/harness/run.html?suite=live`: live mode: marks hidden away from the cursor, task boxes, links, and what `@(...)`, `{{...}}`, tables, math, code and tags show
- `http://localhost:1430/harness/run.html?suite=seam`: unlocking a note and locking it again moves nothing: every block, the lock and the well are where they were
- `http://localhost:1430/harness/run.html?suite=panes`: the split: two panes, their focus, what one must know of the other, closing either, and `:w "Title"`
- `http://localhost:1430/harness/run.html?suite=repl`: the REPL's box as a terminal's: Enter that waits for the parentheses, Tab, Ctrl-C, Ctrl-L, and every session's history with Ctrl-R (see `docs/How to use the REPL.rana`)
- `http://localhost:1430/harness/run.html?suite=transcribe`: a recording dropped on the text being written, on a note then locked or left, and on a note being read
- `http://localhost:1430/harness/run.html?suite=library`: BibTeX and `.nbib` entries into the Library: pasted, by the button, chosen as a file, and dropped
- `http://localhost:1430/harness/run.html?suite=dictation`: the cursor as a record button, in a chat's box and in a note: when it is one, the words typing themselves, where they go, the glow, Vim keys, leaving, and what goes wrong

Keep the page in view while a suite runs. A hidden page (the Browser pane behind another window, a tab in the background)
has its timers slowed to a crawl: timing checks fail and a suite can seem never to finish. The results then start with a
warning, and `window.__harness.hidden` is true; show the page and run it again.
- `http://localhost:1430/harness/run.html?suite=quit`: `:q` / `:quit` ask the app to close, and logging out of a vault (what the first close does) saves the note on show, or asks first for a scratch vault
- `http://localhost:1430/harness/run.html?suite=fuzz&seed=7&steps=80`: a seeded run of random actions (type, retitle, tag, save, open, delete, extract, switch tabs), with the fake backend sometimes slow or failing; after each one the page must still make sense. The same seed and steps replay the same run, so a failure comes with its seed. A suite takes a few seconds per ten steps

Results are on the right of the page. `window.__harness` holds them for a script (`done`, `failed`).

If you change the page on purpose, run the recording with `&record=1`, read the diff of `expected.json`, and keep it if it is what you meant.

| File | Does |
|---|---|
| `mock-core.js` | the fake backend: notes in memory, `__mock.fail` and `__mock.delay` to make a command fail or answer late |
| `mock-event.js`, `mock-dialog.js` | menu events, file dialogs |
| `drive.js` | helpers to press keys, fire events, find things |
| `recording.js`, `checks.js`, `fuzz.js` | the three suites |
| `run.html`, `run.js` | the page that runs a suite and shows the result |
| `vite.config.mjs` | serves `ui/` with the fakes in place of the Tauri modules |

The recording was made in a Chromium-based browser. If another browser differs in a detail such as focus, it is
the recording that needs a second look, not necessarily the page.

Capture checks run with `http://localhost:1430/harness/run.html?capture=1&suite=capture`. They mount the actual shared
note page and check draft-only preview, selection and undo preservation, save errors, and repeated save requests.
