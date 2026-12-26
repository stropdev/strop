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

## Invariants

| ID | Rule | Check |
|---|---|---|
| `SYN-1` | A later pattern takes precedence for equal ranges in one layer | `test`: `tests::rust_function_name_beats_the_generic_identifier_capture`, `spans::tests::query_priority_is_independent_of_match_order` |
| `SYN-2` | Cursor order cannot override layer, specificity or query precedence | `test`: `spans::tests::query_priority_is_independent_of_match_order`, `spans::tests::the_shorter_capture_wins_and_a_later_one_breaks_a_tie` |
| `SYN-3` | Definitions, calls and uses are distinct; changing weight never changes call ink | `test`: `tests::definitions`, `strop-view/src/style.rs::tests` |

## Errors

`HighlightError::Parse` reports an incomplete parse; `HighlightError::Cancelled` means a superseded analysis, not a parse error.
