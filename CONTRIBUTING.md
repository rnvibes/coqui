# Contributing to Coqui

Thanks for helping. This file covers setup, the conventions the code follows, and how changes get merged.

## Before you start

- **Agree to the CLA.** Every contribution is accepted under the [Contributor License Agreement](CLA.md). Your first pull request signs it; [CLA.md](CLA.md#how-to-sign) explains how.
- **Licensing.** Coqui is AGPL-3.0-or-later ([COPYING.md](COPYING.md)). Only add code you wrote or code under a compatible license (MIT, Apache-2.0, BSD and similar), and name its source and license in the pull request.
- **Large changes.** Open an issue first for a new tag, a change to the markup or script language, a new dependency, or a new content type, so the design can be agreed before you write it.
- **Read the specs.** [MARKUP_SPEC.md](MARKUP_SPEC.md) is the language in full; [design/SCRIPTS.design.md](design/SCRIPTS.design.md) covers the script design; [docs/CONCERNS.md](docs/CONCERNS.md) lists known security concerns.

## Setup

You need stable Rust, Node 22 and pnpm 10, plus what [Tauri 2 needs on your platform](https://tauri.app/start/prerequisites/). Coqui's chat feature builds on the `teke` crate (see [README.md](README.md#building)), which needs CMake, a C/C++ toolchain and libclang.

```bash
pnpm install
```

```bash
pnpm tauri dev
```

The first build is slow: dependencies compile optimized (see `src-tauri/Cargo.toml`).

## Checks

Run all of these before opening a pull request.

```bash
cargo test --manifest-path src-tauri/Cargo.toml
```

```bash
node --test ui/test/
```

```bash
pnpm build
```

If you changed the page, also run the browser harness (`pnpm harness`, then open `localhost:1430/harness/run.html`; see [ui/harness/README.md](ui/harness/README.md)). If you edited `ui/lang/*.grammar`, run `pnpm grammar` and commit the regenerated parsers.

Unit tests must not need a model or a network. A test that needs a GGUF model is opt-in through `COQUI_TEST_MODEL` and returns early when it is unset. Tests that fail must be fixed, not skipped or weakened.

## Conventions

- **All HTML is written in Rust**, through the one allowlisted writer. Don't build HTML strings elsewhere, and don't relax the allowlist to make a tag work.
- **Scripts are sandboxed.** No files, processes or JavaScript from a note's script. Anything that lets a note reach outside the vault needs a permission, an issue, and a line in [docs/CONCERNS.md](docs/CONCERNS.md).
- **What a restricted audience (MCP, chat) may see goes through the visibility seam** in `src-tauri/src/audience.rs`. Never query notes around it.
- **Errors in a note never block saving.** They are listed above the page with line numbers.
- Match the formatting of the surrounding code: wide lines (about 120 columns). The tree is not `rustfmt`-clean, so don't reformat files you aren't otherwise changing.
- Each Rust module starts with a `//!` paragraph saying what it is for. Comments state what the code does and why, in plain sentences; don't narrate the obvious or reference conversations or tickets.
- When you change behavior that a document in `docs/` or [MARKUP_SPEC.md](MARKUP_SPEC.md) describes, update it in the same pull request. A guide in `docs/` is a `.rana` file, and its `.md` is made from it: edit the `.rana`, then run `pnpm guides`.
- Keep dependencies few. A new crate or package needs a reason in the pull request: what it replaces, its license, and its maintenance state.
- A bug fix comes with a test that covers it.

## Commits and pull requests

- Branch from `main`. Keep each pull request to one change.
- Commit subjects are imperative and describe the change, for example `Add the calendar view`. Use the body for the why.
- Sign off each commit (`git commit -s`).
- In the description, say what changed, why, and how you tested it.

## Reporting bugs

Open an issue with the Coqui commit, your OS, what happened and what you expected, and, if you can, a small note (or a vault) that shows it. Don't attach a vault with real data in it.

## Security

Report vulnerabilities privately; see [SECURITY.md](SECURITY.md).

## Conduct

Be respectful and assume good faith. Critique code, not people. The maintainer may remove comments or contributions, or block contributors, that don't meet this standard.
