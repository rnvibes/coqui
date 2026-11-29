# Steel, with three changes

This is [steel-core](https://github.com/mattwparas/steel) 0.8.3 as published on crates.io (commit 11a57ad), without its
tests and benches. It keeps its own license: MIT or Apache-2.0, see `LICENSE-MIT` and `LICENSE-APACHE`.

The changes are marked `COQUI` in the source: `Engine::isolated_clone` (`src/steel_vm/engine.rs`), and
`Kernel::isolated_clone` with `register_transformer_functions`, taken out of `Kernel::new` (`src/parser/kernel.rs`); and keyword
arguments are found by name and not by address (`same_key`, `src/primitives/lists.rs`), so that a keyword the host makes works; and a program that fails leaves nothing a later one trips on (`run_raw_program`, `forget_modules_since`, `src/steel_vm/engine.rs`): names that a failed run never defined get a slot in the globals, so that using one is an error and not a panic, and modules first compiled by a failed program are forgotten, so that requiring one again says what is wrong with it. `Cargo.toml` drops the tests and benches and silences warnings.

Why: `Engine::clone` makes a copy of the compiler and does not use it, so clones share the table of names while each has
its own values, and a name defined in one breaks the next. To move to a newer Steel, copy its source here and make
the changes again; `cargo test script::` says whether they hold. If Steel offers the same itself, drop this directory
and the `[patch.crates-io]` entry in `src-tauri/Cargo.toml`.
