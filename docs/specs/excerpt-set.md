# Unified Multi-File `ExcerptSet` Buffer

Contract for the unified editable multi-file refactoring & review buffer
(`#1180`, `#1194`, `#74`, `#85`, RFC
`2026-12-28-multifile-review-config-and-extensibility.md`).

## Interface

- `strop_engine::reducers::collect::excerpt_set::{ExcerptOrigin, ExcerptSet, FileExcerpts, ExcerptHunk, CohortReceipt}`
- Origins feeding `ExcerptSet`:
  - `ExcerptOrigin::SearchCollection` (`Space /` → `Ctrl-O`)
  - `ExcerptOrigin::ReplacePreview` (`Space R` project search-and-replace)
  - `ExcerptOrigin::LspWorkspaceEdit` (LSP rename, code actions, and server-initiated `workspace/applyEdit`, `#74`)
  - `ExcerptOrigin::CtlStream` (`strop ctl collect`)
- Visual contract (`#1194`, `excerpt-buffer.svg`):
  - Protected file seam headers (`[x] path  · N hunks` / `[ ] path  · skipped`)
  - Editable excerpt rows with full Vim grammar and multi-cursor support
  - `x` on a file seam header toggles `[x]` ↔ `[ ]` and updates the `:w apply N` count
  - `EXCERPT` bottom key row (`:w apply N · x toggle skip · gf open file · u undo cohort · q discard`) using `ChipTone::Excerpt`

## Rules

- **Protected seams (`EXCERPT-1`):** every edit to an `ExcerptSet` buffer is checked against `strop_kernel::excerpt::admits`. Edits touching seam headers or blank separators are refused while excerpt body lines accept full Vim edits and multi-cursor commands.
- **No preview/commit lie (`#967`):** `ReplacePreview` and `LspWorkspaceEdit` populate the `ExcerptSet` buffer with exact replacement text applied up front; `:w` diffs each included hunk's current buffer lines against its pinned `base_revision` / `base_bytes`.
- **Atomic revision-checked commit (`EXCERPT-1`):** before writing any file, `:w` verifies every included open buffer's `BufferRevision == base_revision` and every included unopened file's disk bytes == `base_bytes`. If ANY target diverged, the entire cohort aborts with zero partial edits or disk writes.
- **Single-step cross-file cohort undo & retention (`EXCERPT-2`, `#85`):** committing records a `CohortReceipt` holding pre-commit bytes and revisions for both open buffers and originally-closed files. Undoing the cohort restores every open and originally-closed target file to its exact pre-commit bytes and revision in one action, without stranding ghost buffers for originally-closed files.
- **Server-initiated `workspace/applyEdit` (`#74`):** incoming LSP `workspace/applyEdit` requests route through ONE `ExcerptSet` review buffer and return the user's real decision (`applied: true` on `:w`, `applied: false` with reason on discard or refusal) without bypassing revision checks.

## Invariants

| ID | Rule | Check |
|---|---|---|
| `EXCERPT-1` | Protected seam headers refuse accidental deletion while excerpt body lines accept full Vim edits; `:w` verifies every target's `base_revision` / disk baseline and aborts the entire cohort with zero partial disk writes on any conflict | `lean`: `strop_kernel::excerpt`; `test`: `crates/strop-engine/tests/multifile_excerpt.rs` |
| `EXCERPT-2` | Undoing a committed `ExcerptSet` cohort restores every open and originally-closed target file to its exact pre-commit bytes and revision in one action | `test`: `crates/strop-engine/tests/multifile_excerpt.rs::cross_file_cohort_undo_and_redo_roundtrip` |
| `EXCERPT-3` | Server-initiated LSP `workspace/applyEdit` opens one `ExcerptSet` review and replies with the user's real decision (`applied: true` vs `false`) without bypassing revision checks | `test`: `crates/strop-engine/tests/multifile_excerpt.rs`, `strop-host::lsp::client::tests` |
