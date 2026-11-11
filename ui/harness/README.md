# Page harness

Runs the real `ui/` in any browser, with the backend and the Tauri calls faked in memory, so the page's own
behaviour can be checked without the app. Dev only; nothing here is built or shipped.

```
pnpm harness
```

Then open one of:

- `http://localhost:1430/harness/run.html?suite=checks`: the checks for the page bugs in `BUGS.md`, pass or fail
- `http://localhost:1430/harness/run.html?suite=recording`: 24 steps through the everyday flows, compared with `expected.json`

Results are on the right of the page. `window.__harness` holds them for a script (`done`, `failed`).

If you change the page on purpose, run the recording with `&record=1`, read the diff of `expected.json`, and keep it if it is what you meant.

| File | Does |
|---|---|
| `mock-core.js` | the fake backend: notes in memory, `__mock.fail` and `__mock.delay` to make a command fail or answer late |
| `mock-event.js`, `mock-dialog.js`, `mock-opener.js` | menu events, file dialogs, opening links |
| `drive.js` | helpers to press keys, fire events, find things |
| `recording.js`, `checks.js` | the two suites |
| `run.html`, `run.js` | the page that runs a suite and shows the result |
| `vite.config.mjs` | serves `ui/` with the fakes in place of the Tauri modules |

The recording was made in a Chromium-based browser. If another browser differs in a detail such as focus, it is
the recording that needs a second look, not necessarily the page.
