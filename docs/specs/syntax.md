# Syntax highlighting

## Purpose

Highlighting assigns semantic classes to visible source ranges. The same query and source must pick the same ink regardless of the order in which the query cursor returns its matches.

## Code

`strop-syntax` compiles queries once per language in `compiled`, gathers captures in `Highlighter` and resolves overlapping spans in `spans::flatten`. `strop-view` translates each class and its emphasis to a style.

## Interface

```rust
Highlighter::highlight(&mut self, rope: &Rope, revision: BufferRevision,
                       first_byte: usize, last_byte: usize) -> Result<Vec<Span>, HighlightError>
```

## Rules

Within the requested byte window, combine the emphasis of every covering capture. For the foreground, prefer an injected language over its host, then a shorter source range, then a later pattern in the query. Only a tie within one pattern uses capture order. A child resolves its own query before its spans join the host.

`function.definition` and `type.definition` name the declaration itself, not a use. Bearers of those classes are bold in the theme's text ink. Calls use the same text ink without added weight. The registry appends local definition patterns after the upstream queries; it never rewrites the vendored text. A language without declarations does not invent them.

For documents under `SYNC_SYNTAX_LIMIT` (2 MiB) with a detected language, `Document` owns a synchronous incremental `Highlighter` and `SyntaxTree` updated inside `Editor::transact` (`settle`) for edits, undo, redo, and reloads, and viewport highlight queries run synchronously without waiting for `AnalysisWorker` (#1181). Documents at or above `SYNC_SYNTAX_LIMIT` switch cleanly to `DisabledTooLarge` without running a synchronous parse.

Per-language `textobjects.scm` queries define `@function.outer`/`@function.inner`, `@class.outer`/`@class.inner`, `@parameter.outer`/`@parameter.inner`, and `@comment.outer` captures (#351). `strop-grammar` resolves `if`/`af`, `ic`/`ac`, `ia`/`aa`, `i/`/`a/`, and function motions (`]m`/`[m`/`]M`/`[M`) through its single pure resolver via `StructuralOracle` so preview and execution operate on identical byte ranges (`Doctrine 2`). Visual `an`/`Alt-o` expands every selection to the smallest strictly enclosing named AST node and pushes the previous selections; `in`/`Alt-i` pops that stack (or falls back to the first strictly smaller named child).

## Invariants

| ID | Rule | Check |
|---|---|---|
| `SYN-1` | A later pattern takes precedence for equal ranges in one layer; and for buffers `< SYNC_SYNTAX_LIMIT`, `doc.syntax_tree().revision() == doc.buf().revision()` immediately after every `transact` (including undo/redo) | `test`: `tests::rust_function_name_beats_the_generic_identifier_capture`, `spans::tests::query_priority_is_independent_of_match_order`, `crates/strop-engine/tests/large_file_syntax.rs` |
| `SYN-2` | Cursor order cannot override layer, specificity or query precedence; every AST text object (`if`/`af`, `ic`/`ac`, `ia`/`aa`, `i/`/`a/`) and structural motion (`]m`/`[m`, `]M`/`[M`) resolves through the single pure `strop-grammar` resolver so operator preview and execute match byte-for-byte | `test`: `spans::tests::query_priority_is_independent_of_match_order`, `spans::tests::the_shorter_capture_wins_and_a_later_one_breaks_a_tie`, `crates/strop-grammar/tests/ast_objects.rs::preview_equals_execute_for_every_ast_object_and_multicursor` |
| `SYN-3` | Definitions, calls and uses are distinct; buffers `>= SYNC_SYNTAX_LIMIT` never run a synchronous parse and emit a one-time quiet status note | `test`: `tests::definitions`, `strop-view/src/style.rs::tests`, `crates/strop-engine/tests/large_file_syntax.rs` |

## Errors

`HighlightError::Parse` reports an incomplete parse; `HighlightError::Cancelled` means a superseded analysis, not a parse error.
