# Soft line-wrap

## Purpose

Soft line-wrap folds logical buffer lines across multiple visual rows without modifying buffer bytes. One pure projection (`strop_core::layout::wrap`) drives display-line motions (`gj`, `gk`, `g0`, `g^`, `g$`), viewport scrolling, caret placement, mouse hit-testing, and `strop-view` painting so screen cells and editor coordinates never disagree (#1183).

## Code

`strop-core::layout::wrap` defines `WrapOptions`, `WrapSegment`, `wrap_line`, `byte_to_visual`, and `visual_to_byte`. `strop-grammar` resolves `gj`, `gk`, `g0`, `g^`, `g$` through `ScreenLayout`. `strop-engine` binds `WrapOptions` + pane content width, maintains `Pane::view_top_subrow`, projects carets and mouse clicks, and toggles options via `:set wrap`/`nowrap`/`wrap!`, `linebreak`, and `breakindent`. `strop-view` paints wrapped segments with gutter line numbers on segment 0 only.

## Interface

```rust
pub struct WrapOptions {
    pub wrap: bool,
    pub linebreak: bool,
    pub breakindent: bool,
}

pub fn wrap_line(line: RopeSlice<'_>, pane_cols: usize, tabstop: usize, opts: WrapOptions) -> WrapSegments;
pub fn byte_to_visual(line: RopeSlice<'_>, line_rel_byte: usize, pane_cols: usize, tabstop: usize, opts: WrapOptions) -> (usize, usize);
pub fn visual_to_byte(line: RopeSlice<'_>, seg_idx: usize, visual_col: usize, pane_cols: usize, tabstop: usize, opts: WrapOptions, allow_eol: bool) -> usize;
```

## Rules

- Default is `wrap = false`, `linebreak = false`, `breakindent = false` (`config.toml` and `:set`).
- Under `wrap = false`, every line is one segment and horizontal scrolling (`Pane::hscroll`) behaves identically to pre-wrap behavior.
- Under `wrap = true`, `hscroll` stays `0`, gutter line numbers render on segment 0 only, and continuation segments indent by `breakindent` (leading whitespace width clamped to `pane_cols / 2`) when enabled.
- Under `linebreak = true`, a line breaks after the last whitespace or break-punctuation character (`breakat`) that fits in the segment before falling back to a mid-word grapheme break.
- `gj`, `gk`, `g0`, `g^`, and `g$` act on wrapped display segments in Normal, Visual, and Operator-pending modes through `strop-grammar`'s single pure resolver (`Doctrine 2`), preserving `desired_column` across short segments.
- `gq{motion}`, `gqq`, and Visual `gq` reflow target line ranges to `textwidth` (default `80`, `:set textwidth=N` / `:set tw=N`, or per-language `textwidth` in `languages.toml`) as one `transact` undo step, preserving paragraph boundaries, fenced code blocks, indentation, Markdown list markers with hanging indent, and line-comment prefixes (`///`, `//!`, `//`, `#`, `--`, `>`) without merging across distinct comment kinds (#1184).

## Invariants

| ID | Rule | Check |
|---|---|---|
| `WRAP-1` | For every byte offset `b <= line.len()`, `byte_to_visual(b)` yields `(seg, col)` with `col < pane_cols.max(1)` (for `b < line.len()`) and `visual_to_byte(byte_to_visual(b))` lands on `b`'s grapheme cluster boundary | `test`: `strop-core::layout::wrap::tests` and `strop-view::wrap::tests` |
| `WRAP-2` | `gj`, `gk`, `g0`, `g^`, and `g$` preserve `curswant` across short and wrapped segments, matching Neovim under `:set wrap linebreak` | `test`: `crates/strop/tests/differential` wrap motion cases |
| `REFLOW-1` | `gq{motion}`, `gqq`, and Visual `gq` execute as one `transact` step, preserve blank lines, fenced code blocks, list markers, and comment prefixes (`///`, `//!`, `//`, `#`, `--`, `>`), and match Neovim over prose and comment reflow | `test`: `crates/strop-engine/tests/reflow.rs`, `crates/strop/tests/differential/gq_reflow.rs` |
