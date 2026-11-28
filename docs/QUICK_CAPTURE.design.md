# Coqui session and quick capture

Implemented for the current app session. There is no session note, new content type, or persistent session manifest.

## Ownership

`session.rs` owns vault tabs, the active tab, and the capture destination. Each tab has its own vault connection,
page cache, opened-note keys and safe-mode state. `VaultState` resolves a command's `vaultId` before asynchronous
work starts. A closed or unknown identity fails instead of falling back to another vault. Chat tools retain their
turn's vault, media URLs include the vault identity, and Scheme literal tags come from their own script session.

The main webview hosts a vault-name dropdown and a live iframe per vault. Each iframe keeps the existing note page mounted,
including its editor, selection, undo history and navigation. It shares the parent window's native IPC transport
and routes requests to its own vault. Menu events reach the visible tab. Capture is a separate, reusable native
webview mounting the same note editor and renderer, with its own draft lifecycle. Its preview supplies an unsaved
note context without inserting a database row.

Capture uses the active open vault, or a scratch vault when there is no available destination. The destination
stays bound until save or discard. Locking it conceals the draft. Unlocking that tab into a different vault is
refused while the draft is retained. Saving a scratch vault as a file retains its identity for capture.

Transfers are main-window operations. They preserve persisted note rows, typed fields, tags and media/ciphertext,
refuse collisions, and commit the destination before deleting source notes. Scripts and AI tools have no transfer
entry point. References by title are preserved; related notes and images are selected explicitly.

On macOS, the optional passive event tap recognizes complete Option taps outside Coqui. It reads no ordinary
key contents. `--capture` forwards a one-byte window action over a user-only local socket before initializing
AppKit. No note text or credentials cross that channel. There is no background/login helper after Quit.

## Verification

Checked on macOS from this checkout, with independently named development bundles:

- Native vault tabs retain an unsaved editor draft across tab switches.
- Moving a note between scratch tabs updates both vaults and preserves its content.
- Native capture accepts multiline paste and renders Rana and Scheme through the existing renderer.
- Hiding and reopening capture retains the draft and returns to Edit.
- Save and Command+Return create a normal note and refresh the main sidebar.
- A subsequent executable launch forwards capture into the running session.
- Final cleanup leaves one current development instance, with the earlier generated bundles removed.

Automated verification:

- Rust: 729 passed, 8 existing opt-in tests ignored. Includes session scoping, destination binding, transfer rollback
  and media preservation, modifier recognition, draft preview without saving, and local socket framing.
- JavaScript unit tests: 89 passed.
- Capture browser harness: 9 passed, including blank saves, preview/selection/undo, failed saves, frozen pending saves,
  and duplicate save requests.
- Existing browser checks: 252 passed and 3 failed. An unchanged HEAD export, with only the browser-only titlebar
  guard needed to run on macOS, produced exactly the same failures and diagnostic values: toolbar expectations,
  time-zone warning presentation, and a one-pixel chat layout assertion.
- Production frontend build and the separate native debug app were built. `git diff --check` passes.

Still requiring manual macOS verification: the actual global gesture with Input Monitoring granted; secure-input
behavior; external-app focus restoration; and multiple displays, Spaces and fullscreen apps. The recognizer is
unit-tested, and the in-app capture path works without permission. The implementation currently uses a floating
Tauri window; an AppKit panel fallback has not been needed by the native checks performed so far.
