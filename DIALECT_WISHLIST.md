# Coqui dialect: wish list (on Steel)

Engine: Steel. The dialect is a reader layer in front of Steel plus a small
set of host-registered forms. Nothing here changes Steel itself.

Status key: **spec** = in the original spec, **agreed** = settled in
discussion, **wish** = proposed, not yet agreed. "Check" = must be verified
against Steel before it can be relied on.

## A. Reader layer (rewrites source to plain s-expressions)

| # | Feature | Form | Status | Check |
| - | ------- | ---- | ------ | ----- |
| 1 | Closers | `\]` closes all open forms in the block; `\name]` closes back to the nearest open form headed `name` | spec | none (reader only) |
| 2 | `def` | `(def (f . params) body ...)` and `(def name expr)` read as `define` | spec | none |
| 3 | Placeholders | `_` and `_1`..`_9`; repeated `_` is the same parameter; outside `#(` wraps the innermost call | spec | none |
| 4 | Lambda shorthand | `#(f ...)` is a lambda with as many parameters as the highest placeholder; with no placeholder it is a thunk, so `#(add 1)` is `(lambda () (add 1))` | agreed | none |
| 5 | Keywords | `:name` evaluates to itself | spec | does Steel have keywords; if not, tagged-value rewrite |
| 6 | Source map | every token keeps line and column through all rewrites, so errors point at what the author typed | spec | how Steel reports error positions |

## B. Forms

| # | Feature | Form | Status | Check |
| - | ------- | ---- | ------ | ----- |
| 7 | `html` | `(html (tag :attr "v" child ...))`; head is a tag, strings are text, `,expr` and `,@expr` return to Scheme; bare symbol child is an error; void and empty list dropped | spec | quasiquote and `,@` support |
| 8 | Node tree | Text, Element (tag, ordered attributes, children), Fragment; scripts return data, only the renderer writes markup | spec | representation still open (list or map) |
| 9 | `creole` | `(creole "...")` parses a Creole string into nodes | spec | none |
| 10 | `each` | `(each list f)` is `(map f list)`, list first so a closer can end the line | spec | none |
| 11 | Aliases | `(alias word node)`, `(chem word ...)`; applied at render time, never in the file | spec | none |

## C. Script blocks and prelude

| # | Feature | Status |
| - | ------- | ------ |
| 12 | `<script>` blocks run top to bottom, one namespace per note, prelude first; the last value replaces the block (node, list of nodes, string, or nothing) | spec |
| 13 | One prelude per vault, reloaded when it changes; it may not rebind a built-in (load error naming the symbol); a prelude error shows on every note | spec |
| 14 | Per-note aliases registered from a note's own script blocks | spec |
| 15 | Errors become error nodes with message, line and column; one failing block never takes down the page | spec |

## D. Wishes from discussion (not in the original spec)

| # | Feature | Status | Check |
| - | ------- | ------ | ----- |
| 16 | One query language: scripts build the same query tree as saved views and the UI, as plain data | agreed | host-function design |
| 17 | Edge predicates in queries: `links-to` (by kind and field), later `reachable` (kinds, direction, depth) | wish | none |
| 18 | Transclusion scope: `self` is B inside B's text, A outside it; optional `(host)` returns A | agreed | per-scope bindings in Steel |
| 19 | Modules as notes: `(use [[Note]])` resolves through the link resolver and records an edge, so renames and invalidation follow | wish | Steel module loading |
| 20 | Dependency recording: each script run records the queries and bodies it read, for caching and invalidation | wish | host-call hook |
| 21 | Runtime errors carry source positions from the reader's map | wish | Steel error API |
| 22 | Provenance-gated execution: scripts run only in trusted notes; imported, clipped or assistant-written notes arrive inert | agreed | none (host side) |
| 23 | Resource limits and purity: bounded execution, no clock, file, network or process access except host-registered functions | agreed | interrupt support, builtin surface |

## E. Steel spike (before building on any of the above)

1. Speed on a realistic workload.
2. Can execution be interrupted or bounded.
3. Which builtins exist, and can any be removed.
4. Do errors carry usable positions.
5. Keywords, quasiquote and `,@`.
6. Threading: the `Engine` is not `Send` or `Sync`; plan one engine per thread.

## F. Retired by choosing Steel

These were decided for a from-scratch language and no longer apply unless the
reader layer imposes them: one table type, zero-indexed sequences, `()` as
`nil` and falsy, no cons cells. Steel is a conventional Scheme, so its lists,
truthiness and indexing apply by default.
