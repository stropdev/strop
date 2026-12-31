---
rfc: 2026-12-28-synchronous-syntax-wrap-and-core-editing
title: Synchronous incremental tree-sitter (< 2 MiB), AST text objects, soft line-wrap (gj/gk), and gq reflow
status: accepted
implementation: partial
authors: [Carbon]
created: 2026-12-28
updated: 2026-12-31
issue: https://github.com/stropdev/strop/issues/1168
milestone: 'Carbon 4: Synchronous tree-sitter, AST objects & soft line-wrap'
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Synchronous incremental tree-sitter (`< 2 MiB`), AST text objects, soft line-wrap (`gj`/`gk`), and `gq` reflow

## Problem and observable outcome

Tracking issue: [#1168](https://github.com/stropdev/strop/issues/1168). Delivery tickets: [#1102](https://github.com/stropdev/strop/issues/1102) and [#347](https://github.com/stropdev/strop/issues/347) (`0.84.0` / Carbon 1 carryover if cut before merge), [#1181](https://github.com/stropdev/strop/issues/1181), [#351](https://github.com/stropdev/strop/issues/351), [#1183](https://github.com/stropdev/strop/issues/1183), [#1184](https://github.com/stropdev/strop/issues/1184), [#1004](https://github.com/stropdev/strop/issues/1004) (Carbon 4). Amends legacy 0001 (`2026-08-31-vision-and-design.md`, Doctrine 1), 0111 (`2026-11-17-highlighting.md`), and `2026-11-29-pending-key-cards-and-surround.md` ([#339](https://github.com/stropdev/strop/issues/339)).

**Four daily-driver editing gaps exist in `0.84.0`:**

1. **Marks off `m` break muscle memory (`#1102`).** Putting surround on `ms`/`mr`/`md` and forcing marks onto `gm{a-z}` violates Doctrine 1 (*the vim grammar is the product*), and `0.82.0` already removed `mm`, `mi`, and `ma`.
2. **Asynchronous tree-sitter prevents synchronous AST text objects and forces interim highlight drift.** Today every parse runs on a background `AnalysisWorker` (`editor/analysis/worker.rs`). Because `strop-grammar` is pure and synchronous (`Doctrine 2: preview == execute`), it cannot read an async worker's stale syntax tree — leaving `strop` without structural text objects (`if`/`af`, `ic`/`ac`, `ia`/`aa`), method motions (`]m`/`[m`), or syntax-node expand/shrink (`#351`), while forcing ~1,500 lines of interim edit-shifted highlight `Presentation` approximations and `ResolutionWorker` deferred-input queues. Yet an incremental `tree_sitter::Parser::parse` after `Tree::edit` on a `< 2 MiB` buffer is pure CPU computation taking **30–250 µs** — 50× faster than a 60 Hz frame.
3. **No soft line-wrap (`:set wrap`, `gj`/`gk`).** Every long Markdown paragraph, commit description, doc comment, or log line horizontally scrolls off the right edge of the pane.
4. **No `gq` prose and comment reflow.** Editing a multi-line Rust `///` doc comment or Markdown paragraph requires manual line-splitting.

**Observable outcome.**

- **Marks & surround (`#1102`, `#347`):** `m{a-zA-Z}` sets marks (`'` and `` ` `` jump as in Vim); `gm` is deleted; surround uses `ys{motion}{char}`, `yss{char}`, `cs{old}{new}`, `ds{char}`, and Visual `S{char}` (including call `f` and HTML/XML tag `t`).
- **Synchronous incremental tree-sitter (`< 2 MiB`, `#1181`):** `Document` owns its `SyntaxTree` directly for buffers `< 2 MiB` and updates it synchronously inside `World::transact`. Highlight queries run synchronously over visible viewport rows in `Engine::view()`. Large buffers (`>= 2 MiB`) degrade gracefully without blocking the UI.
- **AST text objects & structural motions (`#351`):** `strop-grammar` resolves `if`/`af` (function), `ic`/`ac` (class/struct/impl/trait/type), `ia`/`aa` (parameter/argument with smart comma range on `aa`), `]m`/`[m` and `]M`/`[M` (next/prev function start/end), and Visual structural expand/shrink (`Alt-o`/`Alt-i` and `an`/`in`) across every selection with exact preview == execute parity.
- **Soft line-wrap & reflow (`#1183`, `#1184`):** `:set wrap` / `:set nowrap` (`wrap`, `linebreak`, `breakindent`), display-line motions (`gj`, `gk`, `g0`, `g^`, `g$`), accurate wrapped-row mouse hit-testing and under-line card placement, and `gq{motion}` / `gqq` / Visual `gq` comment-aware reflow diffed against Neovim.

**Non-goals.** Synchronous full-file tree-sitter parses on multi-megabyte generated logs (`>= 2 MiB`); variable-width proportional font wrapping.

## Proof and test obligations

Pure wrap-segment coordinate projection (`byte_offset <-> (logical_line, seg_idx, display_col)`) is verified by exhaustive property tests and Neovim differential motion comparisons; operator-motion span lowering stays pure and shared between preview and execute (`Doctrine 2`).

| ID | Invariant | Held by |
|---|---|---|
| `SYN-1` | For every buffer with `len_bytes < SYNC_SYNTAX_LIMIT` (2 MiB) and a supported language, `doc.syntax_tree().revision == doc.revision()` immediately after every `World::transact` (including undo and redo) | `test`: `strop-engine` `proptest-state-machine` ([#1185](https://github.com/stropdev/strop/issues/1185)) and `debug_assert!` at end of `World::transact` |
| `SYN-2` | Every AST text object (`if`/`af`, `ic`/`ac`, `ia`/`aa`) and motion (`]m`/`[m`, `]M`/`[M`, expand/shrink) resolves through the single pure `strop-grammar` resolver; operator preview highlights the exact byte ranges that execution mutates (`Doctrine 2`) | `test`: `crates/strop-grammar/tests/ast_objects.rs::preview_equals_execute_for_every_ast_object_and_multicursor` |
| `SYN-3` | Opening or editing a buffer crossing `>= 2 MiB` never runs a synchronous parse over `SYNC_PARSE_BUDGET` and never blocks input→render (`Doctrine 3`) | `test`: `crates/strop-engine/tests/large_file_syntax.rs` |
| `WRAP-1` | Under `WrapLayout`, every byte offset `b <= line.len()` maps to a unique `(seg, col)` with `col < pane_text_cols`, and `visual_to_byte(byte_to_visual(b))` lands on `b`'s grapheme cluster boundary | `test`: property test `strop-view/src/wrap/tests.rs` over ASCII, tabs, wide CJK, and ZWJ emoji ([#1004](https://github.com/stropdev/strop/issues/1004)) |
| `WRAP-2` | `gj`, `gk`, `g0`, `g^`, and `g$` preserve `curswant` (desired display column) across short and wrapped segments, matching Neovim under `:set wrap linebreak` | `test`: Neovim differential corpus `tests/differential/wrap_motions.rs` |
| `REFLOW-1` | `gq{motion}`, `gqq`, and Visual `gq` execute as one `World::transact` step, preserve code/non-comment lines and comment prefixes (`//`, `///`, `//!`, `#`, `--`), and match Neovim's `gq` over the prose and comment corpus | `test`: Neovim differential corpus `tests/differential/gq_reflow.rs` |

## Decision and alternatives

### D1. Marks back on `m`, surround on `ys` / `cs` / `ds` / Visual `S` (`#1102`, `#347`)

- Normal `m{a-z}` sets buffer-local mark `{a-z}`; `m{A-Z}` sets global file mark `{A-Z}`. `'{mark}` jumps to first non-blank of the mark's line; `` `{mark} `` jumps to exact byte position. `gm` is removed with no alias.
- Normal `ys{motion}{char}` adds surrounding pair `{char}` around `{motion}`; `yss{char}` surrounds the current line (trimming leading/trailing indentation); `ds{char}` deletes the innermost enclosing `{char}`; `cs{old}{new}` replaces `{old}` with `{new}`; Visual `S{char}` surrounds every active selection (`R` remains linewise visual change).
- `{char}` includes bracket pairs (`(`, `)`, `[`, `]`, `{`, `}`, `<`, `>`), quotes (`"`, `'`, `` ` ``), function calls (`f`, prompting interactively with live preview for the callee name), and HTML/XML tags (`t`, prompting for `<tag attr>` and closing with `</tag>`, `#347`).
- Pending-key cards after `y`, `c`, and `d` include the `s` surround row, and `strop compat` removes `m` from Reassigned keys (leaving Visual `s` as the single Helix selection-match key).

### D2. Synchronous incremental tree-sitter (`< 2 MiB`)

`strop-syntax` is pure CPU data transformation (`no I/O`, `tier = "core"`, `layer = "foundation"`). Moving it out of `AnalysisWorker` for normal source files simplifies half the engine:

1. **Ownership:** `Buffer` / `Document` holds `syntax: Option<SyntaxState>`, containing the compiled `LanguageId`, the current `tree_sitter::Tree` stamped with `BufferRevision`, and injection sub-trees.
2. **Synchronous update in `World::transact`:** When `Buffer::replace_validated` commits a batch of sorted edits `(byte_range, old_end_point, new_end_point)`, `Document` immediately calls `tree.edit(&InputEdit { .. })` for each replacement and runs `parser.parse_with(..., Some(&tree))` when `rope.len_bytes() < 2 * 1024 * 1024`.
   - Typical single-keystroke incremental re-parse in Rust/TypeScript/Go/Python on a 2,000-line file: **40–160 µs**.
   - On undo/redo, `World::transact` applies the inverse `InputEdit`s and incrementally re-parses in the same sub-200 µs envelope (no full re-parse needed).
3. **Viewport-bounded highlight query in `Engine::view()`:** `strop-syntax::highlight_range(&tree, &rope, visible_byte_range)` executes `QueryCursor::set_byte_range(first_visible_byte..last_visible_byte)` synchronously during `Engine::view()` (~50–150 µs for 60 visible rows).
4. **Large-file cutoff (`>= 2 MiB`):** When `rope.len_bytes() >= 2 * 1024 * 1024`, `syntax` switches cleanly to `SyntaxMode::DisabledTooLarge` (emitting a one-time quiet status note), ensuring 50 MiB JSON or log files open and edit instantaneously with zero parser stall.
5. **Deleted complexity:** `editor/analysis/presentation.rs` (edit-shifted approximate highlight spans) and `ResolutionWorker` async deferral for ordinary grammar motions/objects are deleted. Background tickets remain only for genuinely heavy cross-line jobs (e.g. full-document symbol outline indexing on very large files or project search).

### D3. AST text objects and structural navigation (`strop-syntax` + `strop-grammar`)

`strop-syntax` ships curated `textobjects.scm` queries per language defining standardized captures:
- `@function.outer` / `@function.inner` → `af` / `if`, plus `]m` / `[m` (next/prev `@function.outer` start) and `]M` / `[M` (next/prev `@function.outer` end)
- `@class.outer` / `@class.inner` (structs, enums, traits, impls, classes, modules) → `ac` / `ic`
- `@parameter.outer` / `@parameter.inner` (function parameters, call arguments, array/tuple elements, struct fields) → `aa` / `ia` (where `aa` absorbs the trailing `, ` — or leading `, ` on the last argument — so `daa` leaves clean syntax!)
- `@comment.outer` → `a/` / `i/` (contiguous comment block)

`strop-grammar`'s pure resolver accepts an optional `&dyn StructuralOracle` trait (implemented over `strop_syntax::SyntaxTree`). Because `doc.syntax_tree()` is always at `doc.revision()` for `< 2 MiB` buffers:
- typing `d` then hovering/typing `af` or `ia` runs the **exact same** pure `resolve()` path for preview and execution (`Doctrine 2`);
- multi-cursor commands (`daf`, `cia`, Visual `Alt-o` expand to smallest strictly enclosing named AST node, `Alt-i` shrink along recorded expansion stack) act independently and deterministically on every selection in `SelectionSet`.

### D4. Soft line-wrap (`WrapLayout`, `gj`/`gk`) and `gq` reflow

**Soft line-wrap (`WrapLayout`):**
- Configuration & options: `wrap = false` by default in `config.toml` (code stays crisp unless opted in; Markdown/help/commit-message buffers can enable buffer-local `:set wrap`), toggled live via `:set wrap`, `:set nowrap`, `:set wrap!`, `:set linebreak`, `:set breakindent`.
- `WrapLayout::wrap_line(line_slice, pane_cols, tabstop, linebreak, breakindent) -> SmallVec<[WrapSegment; 4]>`:
  - Pure, allocation-free for unwrapped lines (`SmallVec` inline capacity).
  - Under `linebreak = true`, breaks before the last ASCII whitespace / punctuation break opportunity before `pane_cols`, falling back to mid-word grapheme break only when a single word exceeds `pane_cols`.
  - Under `breakindent = true`, continuation segments `1..` indent visually by the logical line's leading whitespace width (clamped to `pane_cols / 2`), so wrapped indented code and Markdown lists align cleanly under their text column.
  - Shared by `strop-engine` (for `gj`, `gk`, `g0`, `g^`, `g$`, `zt`/`zz`/`zb`, viewport scroll `view_top` + `view_top_subrow`, and mouse click/drag coordinates) and `strop-view` (for gutter numbers on segment 0, blank continuation gutters, selection/search spans, and under-line hover/diagnostic placement).

**`gq` prose and comment reflow:**
- `gq{motion}`, `gqq` (current line), and Visual `gq` resolve target line ranges through `strop-grammar` and format paragraphs to `textwidth` (default `80`, `:set textwidth=N`, or `textwidth` in `languages.toml`).
- Recognizes and preserves comment prefixes per contiguous block (`/// `, `//! `, `// `, `# `, `-- `, `> `) and Markdown list markers (`- `, `* `, `1. ` with hanging continuation indent), never joining across blank lines, fenced code blocks, or differing comment prefixes.

### Alternatives considered

- **Keep tree-sitter on `AnalysisWorker` and pass cached trees back to `strop-grammar`.** Rejected: if the user types `ciw` then immediately `daf`, or replays a macro `10@q`, an async tree lags `BufferRevision`, either forcing input deferral queues or causing AST text objects to slice stale byte offsets! Synchronous `< 2 MiB` incremental parsing eliminates the race by construction.
- **Wrap only inside `strop-view` without teaching `strop-engine` about `WrapLayout`.** Rejected: `gj`/`gk`, mouse clicks, `zz`/`zb` viewport scrolling, and under-line completion/hover cards would disagree with what is painted on screen.

## Compatibility and delivery

1. **`#1102` and `#347`** (`m` marks and `ys`/`cs`/`ds`/Visual `S` surround): land first (in `0.84.0` if before tag, otherwise first PR of Carbon 1).
2. **Carbon 4, step 1 ([#1181](https://github.com/stropdev/strop/issues/1181)):** move incremental tree-sitter synchronous into `Document` / `World::transact` for `< 2 MiB` buffers; delete interim highlight `Presentation` shifts.
3. **Carbon 4, step 2 ([#351](https://github.com/stropdev/strop/issues/351)):** add `textobjects.scm` queries and wire `if`/`af`, `ic`/`ac`, `ia`/`aa`, `]m`/`[m`, and structural expand/shrink through `strop-grammar`.
4. **Carbon 4, step 3 ([#1183](https://github.com/stropdev/strop/issues/1183), [#1004](https://github.com/stropdev/strop/issues/1004)):** ship `WrapLayout`, `:set wrap`/`linebreak`/`breakindent`, `gj`/`gk`/`g0`/`g^`/`g$`, wrapped mouse/overlay projection, and multi-codepoint cluster tests.
5. **Carbon 4, step 4 ([#1184](https://github.com/stropdev/strop/issues/1184)):** ship `gq{motion}`, `gqq`, and Visual `gq` comment/prose reflow.

## Decision log and as-built notes

- 2026-12-28: accepted by the maintainer for Carbon 4 (with `#1102` and `#347` already approved on 2026-12-27). Amends legacy 0001 Doctrine 1, 0111, and `2026-11-29-pending-key-cards-and-surround.md`.
- 2026-12-31 (M3 Faithfulness audit, [#1214](https://github.com/stropdev/strop/issues/1214)): corrected `implementation` from `complete` to `partial`. D2 (synchronous `< 2 MiB` tree-sitter, `#1181`), D3 (AST text objects & `]m`/`[m`, `#351`), and D4 (soft line-wrap `gj`/`gk` & `gq` reflow, `#1183`, `#1184`) shipped in `v0.85.0`. D1 (`m{a-zA-Z}` marks + `ys`/`yss`/`cs`/`ds`/Visual `S` surround, deleting `gm` & `ms`/`mr`/`md`) did **not** land in `v0.85.4` and is scheduled in `0.86-M2` under [#1102](https://github.com/stropdev/strop/issues/1102), [#347](https://github.com/stropdev/strop/issues/347), and [Editing Grammar Completion & Pruning](2026-12-31-editing-grammar-completion-and-pruning.md).
