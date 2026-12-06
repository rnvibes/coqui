# Copying

Coqui: a programmable notes database.
Copyright (C) 2026 Aldeberan and the Coqui contributors.

This program is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more details.

You should have received a copy of the GNU Affero General Public License along with this program. If not, see <https://www.gnu.org/licenses/>.

The full license text is in [LICENSE](LICENSE). The SPDX identifier is `AGPL-3.0-or-later`.

## What this covers

Everything in this repository is covered except the third-party code listed below. That includes the Rust backend (`src-tauri/`), the page (`ui/`), the documentation (`docs/`, `design/` and the top-level `.md` files), and the example notes and themes (`examples/`).

## Network use (section 13)

Coqui is a desktop application, but it can start a local MCP server (`:mcp on`, see [docs/How to share notes with an AI.md](<docs/How to share notes with an AI.md>)). If you modify Coqui and let other users interact with your modified version over a network, you must offer those users the complete corresponding source of your version, at no charge, through a standard means of software copying. Running an unmodified Coqui, or using it only on your own machine, carries no such duty.

## Source file header

New source files should carry this header (in the file's comment syntax):

```
// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The Coqui contributors
```

## Third-party components

| Component | How it is used | License |
|---|---|---|
| [teke](https://github.com/) (local-model engine over llama.cpp) | Rust dependency, `src-tauri/Cargo.toml` | AGPL-3.0-or-later; it bundles llama.cpp (MIT) |
| Rust crates | resolved by Cargo (`src-tauri/Cargo.lock`) | Each crate's own license, mostly MIT, Apache-2.0 or both. SQLCipher is BSD-style; OpenSSL is Apache-2.0 |
| npm packages | resolved by pnpm (`pnpm-lock.yaml`) | Each package's own license: CodeMirror, Lezer, KaTeX and Phosphor Icons are MIT; Tauri is MIT or Apache-2.0 |
| Steel (Scheme) | Rust dependency; `steel-core` is in `src-tauri/vendor/steel-core`, with one addition (see its `COQUI.md`) | MIT or Apache-2.0 |
| PDFium | loaded at run time by `pdfium-render` when a PDF is viewed; not in this repository | BSD-3-Clause and Apache-2.0 |

MIT, BSD and Apache-2.0 code may be combined with AGPL-3.0 code, and the combined work is distributed under the AGPL. The third-party code keeps its own license and notices. Do not remove them.

To list the license of every crate in a build:

```bash
cargo install cargo-license
```

```bash
cargo license --manifest-path src-tauri/Cargo.toml
```

## Models

Coqui does not include any model weights. GGUF models you load carry their own licenses and use policies, which apply independently of Coqui's license.
