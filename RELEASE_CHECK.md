# Coqui: release checklist

**Date of audit:** 2026-11-17
**Repo state audited:** `main` @ `659e926` plus uncommitted work (95 commits, 1 local branch besides `main`, 1 stash, no remote, no tags)
**Status:** not released, not visible. **Not ready to publish.** Two blockers (B1, B2).

`[x]` done in the working tree (uncommitted) · `[ ]` open · **Decision** needs the maintainer.

---

## Scope decisions (2026-11-17)

- First release is **macOS only** (where development happens).
- [ ] **Windows parity needed before a Windows release:** check teke builds on Windows (`tools-fs` is Unix-only), vendored OpenSSL/SQLCipher build (Perl, NASM), PDFium for win-x64/arm64, installer and signing, CI runner.
- [ ] **Linux parity needed before a Linux release:** same checks, plus AppImage rpath for PDFium and Tauri system libraries.
- [ ] **GPU backends for Windows and Linux (Vulkan, optional CUDA) are tabled** until those platforms are in scope.

## Blockers

- [ ] **B1. `teke` is a local path dependency.** `src-tauri/Cargo.toml` has `teke = { path = "../../teke" }` and `teke-chat = { path = "../../teke/crates/teke-chat" }`. A fresh clone does not build, and `.github/workflows/ci.yml` fails. Fix: publish teke first (see its own checklist), then switch both to `git = "..."` with a pinned `rev` or `tag`; update the README "Building" section and CI to match.
- [ ] **B2. History decisions (see "History").** Settle them before the first push; after the push they are permanent.

## Legal

- [x] `LICENSE`: AGPL-3.0 text (copied from teke)
- [x] `COPYING.md`: notice, scope, section 13 note, third-party table, SPDX header
- [x] `CLA.md`: adapted from teke's CLA v1.0, empty signatory table
- [x] `Cargo.toml` and `package.json` declare `AGPL-3.0-or-later`
- [x] Maintainer name decided 2026-11-17: **Aldeberan** (the maintainer's coder pen-name), used in `CLA.md` and `COPYING.md` in both projects
- [ ] Make the git identity match: this repo's commits are `Blood Orange <blood.orange@noreply.org>`; teke has `Aldeberan` and `aaldevrn`. Choose one author name and one noreply email for both (part of the History decision)
- [ ] Replace the placeholder teke URL in the `COPYING.md` third-party table
- [ ] Add SPDX headers (`// SPDX-License-Identifier: AGPL-3.0-or-later`) to source files: ~100 `.rs`, `ui/*.js`; skip generated `ui/lang/*-parser*.js`
- [ ] Run `cargo license --manifest-path src-tauri/Cargo.toml` and `pnpm licenses list`; confirm nothing is AGPL-incompatible (e.g. no GPL-2.0-only, no proprietary)
- [ ] Confirm PDFium handling: `pdfium-render` loads a binary at run time; say in docs where users get it, and bundle its BSD/Apache notices if you ship it
- [ ] Confirm icons (`src-tauri/icons/`) and the Phosphor icon use are yours to license or are properly credited
- [ ] Confirm the `examples/*.css` themes (`tomorrow-day`, `tomorrow-night`) are credited: Tomorrow Theme is MIT, copyright Chris Kempson
- [ ] Confirm CLA sign-off flow: decide whether to enforce it (CLA bot such as CLA Assistant) or rely on the PR-description line

## Personal data and secrets

- [x] No secrets, keys, tokens or private emails in the tree or any commit (checked)
- [x] No `.DS_Store`, `.env`, `node_modules` or key files ever committed (checked)
- [x] Removed `/Users/aldeberan/Models/...` hardcoded model paths from `src-tauri/src/llm.rs` tests; the opt-in test now reads `COQUI_TEST_MODEL` / `COQUI_TEST_MMPROJ`
- [x] `.gitignore` extended: `.env*`, `*.gguf`, `*.coqui-vault`, `.claude/settings.local.json`
- [ ] The old path `/Users/aldeberan/` still exists in history (8 commits, first `a4c9ad3`). It now matches the pen-name, so it is less sensitive; it still exposes the OS account name and a home-directory layout. See History
- [ ] `.claude/launch.json` is tracked; decide whether to keep it public or `git rm --cached` it

## History

Facts: author and committer on all 98 commits is `Blood Orange <blood.orange@noreply.org>` (the intended public name is now Aldeberan); every commit carries timezone `-0500`; 29 commits end with `Co-Authored-By: Claude Sonnet 5.5`; `stash@{0}` holds an unfinished refactor of `ui/note.js`; branch `themes-and-font-settings` is already merged.

- [ ] **Decision:** rewrite or squash the history before the first push, or keep it. Options: (a) keep as is; (b) `git filter-repo` to drop the `/Users/aldeberan/` path from `llm.rs`, strip the Claude trailers, and normalize the timezone (`--commit-callback`); (c) one fresh "Initial commit". Saved preference: no attribution trailers, so (a) conflicts with it.
- [ ] **Remove all `Co-Authored-By: Claude` trailers** from history (decided 2026-11-17; Coqui 29 commits, teke 119) and add none going forward. Credit the AI agents in the README instead (add a short "Credits" section)
- [ ] Drop or apply `stash@{0}` (it is not pushed, but should not be forgotten)
- [ ] Delete the merged branch `themes-and-font-settings`
- [ ] Commit message quality: several early messages are very long single lines (e.g. `81f34af`, `58a816e`). Fine to keep; only matters if you rewrite anyway
- [ ] Pending, uncommitted work to land first (git status): the `.coqui` → `.rana` renames of `examples/`, `examples/sidebar-notes.rana`, edits in `src-tauri/src/*` and the docs, and everything in this checklist

## Chat setup feature (planned)

- [ ] Chat is off by default; a toggle at the login screen (off to on) opens a setup dialog: recommended model download, optional multimodal projector, memory probe with default context and max-token limits, warning on insufficient hardware
- [ ] Toggle, models folder and hardware defaults live in app config outside the vault; model name and samplers live in the per-vault chat note
- [ ] Recommended-model table shipped as a data file in the repo (vendor or packager repos such as Unsloth or bartowski; four tiers by memory: 8 GB, 16 GB, 32 GB, more than 32 GB). Dialog and docs carry the line: "The following model choices are developer recommendations, use them at your own discretion."
- [ ] Before each release: every pinned repo, filename and SHA-256 still resolves; each model's licence is shown and accepted; the table's "as of" date is current
- [x] Remove the hardcoded personal default model and the `~/Models` assumption (chats; the decision model's default is still in teke)
- [ ] Sampler fields in the chat note (temperature, top-k, top-p, min-p, repeat penalty, mirostat, seed, max tokens) with documented ranges
- [ ] Bundle PDFium prebuilts (macOS arm64 and x64 for now), pinned checksums, notices in `COPYING.md`, codesign and notarize

## Docs

- [x] `README.md`: Building, Contributing, License sections added
- [x] `CONTRIBUTING.md`, `SECURITY.md` added (conduct section lives in CONTRIBUTING, as in teke)
- [ ] Enable GitHub **private vulnerability reporting** (SECURITY.md depends on it)
- [ ] README says "Rana" while the content type is still `text/vnd.coqui` and the project is called Coqui. Explain the naming in one paragraph (Rana = the markup language, Coqui = the app) so newcomers are not confused
- [ ] README: add a screenshot and install/run instructions for end users (right now it is developer-only); there are no releases or binaries yet
- [x] Working notes `BUGS.md`, `DIALECT_WISHLIST.md`, `RANA_UI_SIDEBAR.md`, `RANA_UI_STYLES.md` moved to `docs/internal/` (git-ignored, untracked); links to them removed (done 2026-11-17, uncommitted)
- [ ] Convert the open items in `docs/internal/BUGS.md` (especially "Needs a decision") to GitHub issues after launch
- [ ] These four files still exist in history unless history is rewritten (see History)
- [ ] Review `docs/CONCERNS.md` and `design/SCRIPTS.design.md` (kept public)
- [ ] `src-tauri/retired/*` (retired Creole/Markdown parsers as `.txt`): delete (the history keeps them) or explain
- [ ] `CHANGELOG.md` (optional; none exists)
- [ ] Issue and PR templates in `.github/` (optional): a bug template that warns not to attach real vaults, and a PR template with the CLA line
- [ ] `CODE_OF_CONDUCT.md` (optional; a short conduct paragraph is in CONTRIBUTING)

## Code hygiene

- [x] No `TODO`/`FIXME`/`dbg!`/`console.log` left in the tracked sources (3 `FLOATING_TODO`/`ZONED_TODO` UI strings in `ui/note-fields.js` are intentional "not implemented" notices; check wording before release)
- [x] 6 `eprintln!` calls in `src-tauri/src` log refresh failures: acceptable for a desktop app; consider the `log` crate
- [ ] `cargo test` and `node --test ui/test/` pass on a clean checkout (only `cargo check --tests` was run in this audit; 2 dead-code warnings to clean)
- [ ] `cargo clippy` pass, decide on `rustfmt` (the tree is not rustfmt-clean; CONTRIBUTING says so)
- [ ] `tauri.conf.json` has `"csp": null`; set a real Content-Security-Policy before shipping binaries (the page renders note HTML)
- [ ] `identifier` is `app.coqui`; confirm you own or can use that reverse-domain identifier
- [ ] `version` is `0.1.0` in three places (`package.json`, `Cargo.toml`, `tauri.conf.json`); bump together at release

## CI and repo setup (after B1)

- [ ] CI (`.github/workflows/ci.yml`) passes with the git-based teke dependency (needs CMake and libclang on the runner; checkout submodules if teke needs them)
- [ ] Add `cargo clippy`, `pnpm build` is already there
- [ ] Decide repository name, description, topics, default branch protections
- [ ] Create the GitHub repo **private first**, push, check CI, then flip to public
- [ ] Add the remote (none now) and the first tag (e.g. `v0.1.0`) only after the above

## Final pre-publish pass (run on the exact commit you will push)

- [ ] `git log --all --format='%an <%ae> %cn <%ce>' | sort -u` shows only the identity you want public
- [ ] `git grep -nIiE 'aldeberan|/Users/|alopez|gmail'` (current tree) and `git log --all -S'aldeberan'` (history) return nothing
- [ ] `git log --all --format=%B | grep -ci 'co-authored'` matches your preference
- [ ] `git status` clean; `git stash list` empty; no untracked files you did not mean to leave out
- [ ] A fresh `git clone` of the result builds and its tests pass
