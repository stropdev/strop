//! Pure soft line-wrap layout (`#1183`, `WRAP-1`).
//!
//! Shared by `strop-grammar` (`gj`/`gk`/`g0`/`g^`/`g$`), `strop-engine`
//! (viewport scroll, caret/extra-caret/card projection, mouse hit-testing),
//! and `strop-view` (wrapped row painting) so every consumer agrees on the
//! exact `(segment, visual_col)` of every byte offset.

use std::ops::Deref;

use ropey::RopeSlice;

use super::RopeGraphemes;
use crate::id::DisplayColumn;

/// Line-wrapping options (`:set wrap`, `:set linebreak`, `:set breakindent`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct WrapOptions {
    pub wrap: bool,
    pub linebreak: bool,
    pub breakindent: bool,
}

/// One visual row slice of a logical buffer line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrapSegment {
    /// Start byte offset within the logical line.
    pub start_byte: usize,
    /// Exclusive end byte offset within the logical line.
    pub end_byte: usize,
    /// Absolute logical display cell at `start_byte` (for tab-stop continuity).
    pub start_cell: usize,
    /// Visual indentation in cells painted before `start_byte` on continuation rows (`0` on row 0).
    pub indent: usize,
    /// Display columns consumed by the text in `start_byte..end_byte`.
    pub text_cols: usize,
}

/// Zero-allocation single-segment fast path for unwrapped or short lines,
/// spilling to a `Vec` only when a line actually wraps across 2+ segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WrapSegments {
    One([WrapSegment; 1]),
    Many(Vec<WrapSegment>),
}

impl Deref for WrapSegments {
    type Target = [WrapSegment];

    fn deref(&self) -> &Self::Target {
        match self {
            WrapSegments::One(one) => one,
            WrapSegments::Many(many) => many,
        }
    }
}

/// Neovim's default `'breakat'` set: whitespace and ASCII break punctuation.
/// When `linebreak = true`, wrapping prefers breaking right after the last
/// break character that fits in the segment.
fn is_breakat(grapheme: &str) -> bool {
    matches!(
        grapheme.as_bytes(),
        [b' '
            | b'\t'
            | b'!'
            | b'@'
            | b'*'
            | b'-'
            | b'+'
            | b'='
            | b';'
            | b','
            | b'.'
            | b'/'
            | b'?'
            | b'^'
            | b'_'
            | b'`'
            | b'|'
            | b'~']
    )
}

/// Visual leading whitespace width of `line`, clamped so continuation segments
/// always keep at least half the pane width (and at least 1 cell) for text.
fn break_indent_cols(line: RopeSlice<'_>, pane_cols: usize, tabstop: usize) -> usize {
    if pane_cols <= 1 {
        return 0;
    }
    let mut cols = 0usize;
    for (span, grapheme) in RopeGraphemes::new(line, tabstop) {
        if matches!(grapheme.as_bytes(), [b' ' | b'\t']) {
            cols = span.cell.get().saturating_add(span.width);
        } else {
            break;
        }
    }
    cols.min(pane_cols / 2)
}

/// Split one logical line into visual display segments for `pane_cols` text
/// columns. Guarantees:
/// - Always returns at least one segment (even for empty lines).
/// - Segments contiguously partition `0..line.len_bytes()`.
/// - Each segment's `indent + text_cols <= pane_cols` whenever `pane_cols >= 2`
///   (and a 2-cell wide cluster in a 1-col pane still makes forward progress).
pub fn wrap_line(
    line: RopeSlice<'_>,
    pane_cols: usize,
    tabstop: usize,
    opts: WrapOptions,
) -> WrapSegments {
    let tab = tabstop.max(1);
    let len = line.len_bytes();
    if !opts.wrap || pane_cols == 0 || len == 0 {
        let text_cols = if len == 0 {
            0
        } else {
            RopeGraphemes::new(line, tab)
                .last()
                .map_or(0, |(s, _)| s.cell.get().saturating_add(s.width))
        };
        return WrapSegments::One([WrapSegment {
            start_byte: 0,
            end_byte: len,
            start_cell: 0,
            indent: 0,
            text_cols,
        }]);
    }

    let continuation_indent = if opts.breakindent {
        break_indent_cols(line, pane_cols, tab)
    } else {
        0
    };

    // Collect grapheme metadata once so linebreak backtracks in O(1) without re-decoding.
    let mut glyphs: Vec<(usize, usize, usize, usize, bool)> = Vec::new();
    for (span, grapheme) in RopeGraphemes::new(line, tab) {
        let end_byte = span.byte.saturating_add(grapheme.len());
        glyphs.push((
            span.byte,
            end_byte,
            span.cell.get(),
            span.width,
            is_breakat(&grapheme),
        ));
    }

    let mut segments: Vec<WrapSegment> = Vec::new();
    let mut idx = 0usize;
    while idx < glyphs.len() {
        let seg_indent = if segments.is_empty() {
            0
        } else {
            continuation_indent
        };
        let (segment, next_idx) = next_segment(&glyphs, idx, pane_cols, seg_indent, opts.linebreak);
        segments.push(segment);
        idx = next_idx;
    }

    if segments.len() == 1 {
        WrapSegments::One([segments[0]])
    } else {
        WrapSegments::Many(segments)
    }
}

fn next_segment(
    glyphs: &[(usize, usize, usize, usize, bool)],
    seg_start_idx: usize,
    pane_cols: usize,
    seg_indent: usize,
    linebreak: bool,
) -> (WrapSegment, usize) {
    let total = glyphs.len();
    let avail = pane_cols.saturating_sub(seg_indent).max(1);
    let seg_start_byte = glyphs[seg_start_idx].0;
    let seg_start_cell = glyphs[seg_start_idx].2;

    let mut used = 0usize;
    let mut last_break_after: Option<(usize, usize)> = None;
    let mut end_idx = seg_start_idx;

    while end_idx < total {
        let (_, _, _, width, breakat) = glyphs[end_idx];
        if used.saturating_add(width) > avail {
            if end_idx == seg_start_idx {
                used = width;
                end_idx += 1;
            }
            break;
        }
        used = used.saturating_add(width);
        end_idx += 1;
        if linebreak && breakat {
            last_break_after = Some((end_idx, used));
        }
    }

    let (final_end_idx, final_cols) = if end_idx < total && linebreak {
        match last_break_after {
            Some((break_idx, break_cols)) if break_idx > seg_start_idx => (break_idx, break_cols),
            _ => (end_idx, used),
        }
    } else {
        (end_idx, used)
    };

    let seg = WrapSegment {
        start_byte: seg_start_byte,
        end_byte: glyphs[final_end_idx - 1].1,
        start_cell: seg_start_cell,
        indent: seg_indent,
        text_cols: final_cols,
    };
    (seg, final_end_idx)
}

/// Map a line-relative byte offset `b <= line.len_bytes()` to `(seg_idx, visual_col)`.
/// `visual_col` includes any `breakindent` prefix on continuation segments and is
/// strictly `< pane_cols.max(1)` whenever `opts.wrap && pane_cols > 0` and
/// `b < line.len_bytes()`.
pub fn byte_to_visual(
    line: RopeSlice<'_>,
    line_rel_byte: usize,
    pane_cols: usize,
    tabstop: usize,
    opts: WrapOptions,
) -> (usize, usize) {
    let tab = tabstop.max(1);
    let len = line.len_bytes();
    let byte = line_rel_byte.min(len);
    let segs = wrap_line(line, pane_cols, tab, opts);
    byte_to_visual_in(line, &segs, byte, pane_cols, tab, opts.wrap)
}

/// Same as [`byte_to_visual`] reusing precomputed `segs`.
pub fn byte_to_visual_in(
    line: RopeSlice<'_>,
    segs: &[WrapSegment],
    line_rel_byte: usize,
    pane_cols: usize,
    tabstop: usize,
    wrap: bool,
) -> (usize, usize) {
    let tab = tabstop.max(1);
    let len = line.len_bytes();
    let byte = line_rel_byte.min(len);
    if segs.is_empty() {
        return (0, 0);
    }
    let seg_idx = segs
        .iter()
        .position(|s| byte >= s.start_byte && byte < s.end_byte)
        .unwrap_or(segs.len() - 1);
    let seg = segs[seg_idx];
    let slice = line.byte_slice(seg.start_byte..seg.end_byte);
    let rel = byte.saturating_sub(seg.start_byte);
    let mut col = seg.indent;
    for (span, grapheme) in RopeGraphemes::new_at(slice, tab, DisplayColumn::new(seg.start_cell)) {
        let g_end = span.byte.saturating_add(grapheme.len());
        if rel < g_end {
            break;
        }
        col = col.saturating_add(span.width);
    }
    if wrap && pane_cols > 0 && col >= pane_cols {
        col = pane_cols - 1;
    }
    (seg_idx, col)
}

/// Map `(seg_idx, visual_col)` back to the line-relative byte offset of the
/// grapheme cluster covering `visual_col` in segment `seg_idx`.
pub fn visual_to_byte(
    line: RopeSlice<'_>,
    seg_idx: usize,
    visual_col: usize,
    pane_cols: usize,
    tabstop: usize,
    opts: WrapOptions,
    allow_eol: bool,
) -> usize {
    let tab = tabstop.max(1);
    let segs = wrap_line(line, pane_cols, tab, opts);
    visual_to_byte_in(line, &segs, seg_idx, visual_col, tab, allow_eol)
}

/// Same as [`visual_to_byte`] reusing precomputed `segs`.
pub fn visual_to_byte_in(
    line: RopeSlice<'_>,
    segs: &[WrapSegment],
    seg_idx: usize,
    visual_col: usize,
    tabstop: usize,
    allow_eol: bool,
) -> usize {
    let tab = tabstop.max(1);
    if segs.is_empty() {
        return 0;
    }
    let idx = seg_idx.min(segs.len() - 1);
    let seg = segs[idx];
    if seg.start_byte == seg.end_byte {
        return seg.start_byte;
    }
    if visual_col < seg.indent {
        return seg.start_byte;
    }
    let target = visual_col.saturating_sub(seg.indent);
    let slice = line.byte_slice(seg.start_byte..seg.end_byte);
    let mut col = 0usize;
    let mut last_byte = seg.start_byte;
    for (span, _) in RopeGraphemes::new_at(slice, tab, DisplayColumn::new(seg.start_cell)) {
        let abs_byte = seg.start_byte.saturating_add(span.byte);
        let next_col = col.saturating_add(span.width);
        if target < next_col {
            return abs_byte;
        }
        last_byte = abs_byte;
        col = next_col;
    }
    if allow_eol && idx + 1 == segs.len() {
        seg.end_byte
    } else {
        last_byte
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ropey::Rope;

    fn grapheme_start_of(line: RopeSlice<'_>, byte: usize, tab: usize) -> usize {
        let len = line.len_bytes();
        if byte >= len {
            return len;
        }
        let mut last = 0usize;
        for (span, grapheme) in RopeGraphemes::new(line, tab) {
            if byte < span.byte + grapheme.len() {
                return span.byte;
            }
            last = span.byte;
        }
        last
    }

    /// WRAP-1: exhaustive coordinate projection checks over ASCII, tabs, wide
    /// CJK, combining marks, and ZWJ emoji across widths and option combinations.
    #[test]
    fn wrap_1_roundtrip_and_bounds_hold_for_unicode_tabs_and_options() {
        let samples = [
            "",
            "a",
            "hello world this is a long line that wraps nicely",
            "    indented code line with several words and punctuation, foo.bar(baz)",
            "\t\ttabbed\tline\twith\tmany\tstops",
            "日本語のテキストとASCIIが混在する長い行",
            "family 👨‍👩‍👧‍👦 and café e\u{0301} combining clusters!",
            "supercalifragilisticexpialidocious",
            "    ",
        ];
        for sample in samples {
            let rope = Rope::from_str(sample);
            let slice = rope.slice(..);
            for tab in [2, 4, 8] {
                for width in [1, 2, 4, 8, 13, 20, 40] {
                    for linebreak in [false, true] {
                        for breakindent in [false, true] {
                            let opts = WrapOptions {
                                wrap: true,
                                linebreak,
                                breakindent,
                            };
                            let segs = wrap_line(slice, width, tab, opts);
                            assert!(!segs.is_empty());
                            assert_eq!(segs[0].start_byte, 0);
                            assert_eq!(segs[0].indent, 0);
                            assert_eq!(segs.last().unwrap().end_byte, slice.len_bytes());
                            for pair in segs.windows(2) {
                                assert_eq!(pair[0].end_byte, pair[1].start_byte);
                                assert!(pair[0].end_byte > pair[0].start_byte);
                            }
                            for b in 0..=slice.len_bytes() {
                                if !sample.is_char_boundary(b) {
                                    continue;
                                }
                                let (seg, col) = byte_to_visual(slice, b, width, tab, opts);
                                assert!(seg < segs.len());
                                assert!(
                                    col < width,
                                    "col {col} >= width {width} for {sample:?} at byte {b}"
                                );
                                if b < slice.len_bytes() {
                                    let back =
                                        visual_to_byte(slice, seg, col, width, tab, opts, false);
                                    let expected = grapheme_start_of(slice, b, tab);
                                    assert_eq!(
                                        back, expected,
                                        "roundtrip failed for {sample:?} b={b} w={width} tab={tab} lbr={linebreak} bri={breakindent}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn linebreak_breaks_at_word_boundaries_and_breakindent_indents_continuations() {
        let rope = Rope::from_str("    alpha beta gamma delta");
        let slice = rope.slice(..);
        let opts = WrapOptions {
            wrap: true,
            linebreak: true,
            breakindent: true,
        };
        let segs = wrap_line(slice, 14, 4, opts);
        let parts: Vec<String> = segs
            .iter()
            .map(|s| slice.byte_slice(s.start_byte..s.end_byte).to_string())
            .collect();
        assert_eq!(parts, vec!["    alpha ", "beta ", "gamma ", "delta"]);
        assert_eq!(segs[0].indent, 0);
        assert_eq!(segs[1].indent, 4);
        assert_eq!(segs[2].indent, 4);
        assert_eq!(segs[3].indent, 4);
    }
}
