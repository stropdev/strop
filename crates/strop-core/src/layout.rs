//! The layout layer (0017, R6 in 0031): one line's byte↔display-cell maps
//! and grapheme boundaries. Every visible-line consumer — renderer, cursor
//! placement, selection overlays, diagnostics, mouse hit-testing — reads
//! this instead of deriving positions by char index.
//!
//! Cells are `id::DisplayColumn` (unsaturated usize): positions past 65535
//! columns stay exact; u16 exists only at the final terminal conversion in
//! the renderer. Storage stays byte-native (`ByteOffset` is canonical); this
//! is the single translation seam. `RopeGraphemes` streams clusters off a
//! rope slice so long lines never pay a whole-line String or layout vector.

use std::borrow::Cow;

use ropey::RopeSlice;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};
use unicode_width::UnicodeWidthStr;

use crate::id::DisplayColumn;
use strop_kernel::viewport::Clip;

mod index;
pub mod wrap;
pub use index::{LayoutCheckpoint, LineLayoutIndex, PreparedLineLayout, INLINE_LAYOUT_BYTES};
pub use wrap::{
    byte_to_visual, byte_to_visual_in, visual_to_byte, visual_to_byte_in, wrap_line, WrapOptions,
    WrapSegment, WrapSegments,
};

/// A terminal cell must contain printable text, never protocol bytes. Use the
/// same one-cell replacement in layout and emission; tab expansion is separate.
pub fn printable_grapheme(grapheme: &str) -> &str {
    if grapheme.chars().any(char::is_control) {
        "\u{fffd}"
    } else {
        grapheme
    }
}

/// Printable metadata with the same grapheme policy as buffer emission.
/// Preserve an already-owned label without copying when no control needs replacing.
pub fn printable_text<'a>(text: impl Into<Cow<'a, str>>) -> Cow<'a, str> {
    let text = text.into();
    if !text.chars().any(char::is_control) {
        return text;
    }
    let mut output = String::with_capacity(text.len());
    for grapheme in text.graphemes(true) {
        output.push_str(printable_grapheme(grapheme));
    }
    Cow::Owned(output)
}

/// One cluster's width: tabs expand to their stop from the ABSOLUTE cell;
/// everything else is the printable form's terminal width.
fn grapheme_width(text: &str, cell: DisplayColumn, tab: usize) -> usize {
    let tab = tab.max(1);
    match text.as_bytes() {
        [b'\t'] => tab - cell.get() % tab,
        // one ASCII byte: printable, or a control shown as one U+FFFD
        [byte] if byte.is_ascii() => 1,
        _ => UnicodeWidthStr::width(printable_grapheme(text)),
    }
}

/// Display width of a register row without constructing a span index.
pub fn text_width(text: &str, tab: usize) -> DisplayColumn {
    text.graphemes(true).fold(DisplayColumn::new(0), |cell, g| {
        cell + grapheme_width(g, cell, tab)
    })
}

/// One grapheme cluster's placement on the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphemeSpan {
    /// Byte offset of the cluster's start within the line.
    pub byte: usize,
    /// Display cell where the cluster starts.
    pub cell: DisplayColumn,
    /// Display width in cells (0 for pure combining/zero-width, 2 for
    /// CJK/emoji, tab expands to its stop).
    pub width: usize,
}

/// Streaming grapheme iteration over a rope slice, chunk-aligned like
/// ropey's own iteration: only a cluster crossing rope chunks needs an
/// owned string. Carries the absolute cell so consumers never re-walk.
pub struct RopeGraphemes<'a> {
    text: RopeSlice<'a>,
    cursor: GraphemeCursor,
    /// The next cluster's start; the segmenter's cursor is moved there
    /// only when it is needed (one-byte clusters skip it).
    at: usize,
    chunk: &'a str,
    chunk_start: usize,
    cell: DisplayColumn,
    tab: usize,
    base_byte: usize,
}

impl<'a> RopeGraphemes<'a> {
    pub fn new(text: RopeSlice<'a>, tab: usize) -> Self {
        Self::new_at(text, tab, DisplayColumn::new(0))
    }

    /// Start at an absolute cell — virtual EOL annotations continue the
    /// line's tab stops instead of restarting at column zero.
    pub fn new_at(text: RopeSlice<'a>, tab: usize, cell: DisplayColumn) -> Self {
        let (chunk, chunk_start, _, _) = text.chunk_at_byte(0);
        Self {
            text,
            cursor: GraphemeCursor::new(0, text.len_bytes(), true),
            at: 0,
            chunk,
            chunk_start,
            cell,
            tab: tab.max(1),
            base_byte: 0,
        }
    }
    /// Resume at a proven grapheme boundary while retaining original line bytes.
    pub fn from_checkpoint(text: RopeSlice<'a>, tab: usize, point: LayoutCheckpoint) -> Self {
        let mut iterator = Self::new_at(text.byte_slice(point.byte.get()..), tab, point.cell);
        iterator.base_byte = point.byte.get();
        iterator
    }
}

impl<'a> Iterator for RopeGraphemes<'a> {
    type Item = (GraphemeSpan, Cow<'a, str>);

    fn next(&mut self) -> Option<Self::Item> {
        let start = self.at;
        if start == self.text.len_bytes() {
            return None;
        }
        if start >= self.chunk_start + self.chunk.len() {
            let (chunk, offset, _, _) = self.text.chunk_at_byte(start);
            self.chunk = chunk;
            self.chunk_start = offset;
        }
        if let Some(end) = self.ascii_boundary(start) {
            self.at = end;
            return Some(self.emit(start, end));
        }
        if self.cursor.cur_cursor() != start {
            self.cursor.set_cursor(start);
        }
        let end = loop {
            match self.cursor.next_boundary(self.chunk, self.chunk_start) {
                Ok(Some(end)) => break end,
                Ok(None) => return None,
                // the cluster may run past this chunk: the segmenter
                // resumed across chunks miscounts a flag split between
                // them, so the cluster is found on contiguous text
                //
                // the other two outcomes (a backward request, an offset
                // outside the text) are not asked of a forward walk over
                // `0..len`; the contiguous scan is right for them too
                Err(
                    GraphemeIncomplete::NextChunk
                    | GraphemeIncomplete::PrevChunk
                    | GraphemeIncomplete::InvalidOffset,
                ) => return Some(self.across_chunks(start)),
                Err(GraphemeIncomplete::PreContext(end)) => {
                    let (chunk, offset, _, _) = self.text.chunk_at_byte(end - 1);
                    self.cursor.provide_context(&chunk[..end - offset], offset);
                }
            }
        };
        self.at = end;
        Some(self.emit(start, end))
    }
}

impl<'a> RopeGraphemes<'a> {
    /// The end of a one-byte cluster at `start`: an ASCII byte followed
    /// by another ASCII byte in the same chunk (or by the end of the
    /// text) always ends a cluster, except CR before LF (UAX #29: no
    /// ASCII character extends, joins or prepends). `None` sends the
    /// segmenter. Most source text never reaches it.
    fn ascii_boundary(&self, start: usize) -> Option<usize> {
        let bytes = self.chunk.as_bytes();
        let at = start.checked_sub(self.chunk_start)?;
        let first = *bytes.get(at)?;
        if !first.is_ascii() {
            return None;
        }
        let next = match bytes.get(at + 1) {
            Some(&next) => Some(next),
            // the next chunk's first byte, or the end of the text
            None => self.text.get_byte(start + 1),
        };
        match next {
            Some(next) => {
                (next.is_ascii() && !(first == b'\r' && next == b'\n')).then_some(start + 1)
            }
            None => Some(start + 1),
        }
    }

    /// The cluster at `start` when it may run past the current chunk:
    /// found by the segmenter on the text from `start` through as many
    /// following chunks as it takes to see the cluster end. `start` is a
    /// boundary, so nothing before it decides the cluster. Allocates, but
    /// only for a cluster at a chunk's end that the one-byte path does
    /// not take.
    fn across_chunks(&mut self, start: usize) -> (GraphemeSpan, Cow<'a, str>) {
        let len = self.text.len_bytes();
        let mut window = self.chunk_start + self.chunk.len();
        let end = loop {
            // NextChunk promises more text, and each retry below has the
            // same precondition. Always advance before scanning again.
            debug_assert!(window < len);
            let (chunk, offset, _, _) = self.text.chunk_at_byte(window);
            window = offset + chunk.len();
            let text = self.text.byte_slice(start..window).to_string();
            let first = text.graphemes(true).next().map_or(0, str::len);
            if start + first < window || window == len {
                break start + first;
            }
        };
        self.at = end;
        // a new cursor: the old one is mid-resumption at the chunk's end
        self.cursor = GraphemeCursor::new(end, len, true);
        if end < len {
            let (chunk, offset, _, _) = self.text.chunk_at_byte(end);
            self.chunk = chunk;
            self.chunk_start = offset;
        }
        self.emit(start, end)
    }

    /// The cluster `start..end`, placed at the current cell.
    fn emit(&mut self, start: usize, end: usize) -> (GraphemeSpan, Cow<'a, str>) {
        // A zero-cell cluster still consumes bytes. Returning an empty
        // cluster would leave the iterator at the same start forever.
        debug_assert!(start < end);
        let text = if start >= self.chunk_start && end <= self.chunk_start + self.chunk.len() {
            // fast path: borrow straight out of the current chunk
            Cow::Borrowed(&self.chunk[start - self.chunk_start..end - self.chunk_start])
        } else {
            let slice = self.text.byte_slice(start..end);
            match slice.as_str() {
                Some(text) => Cow::Borrowed(text),
                None => Cow::Owned(slice.to_string()),
            }
        };
        let width = grapheme_width(&text, self.cell, self.tab);
        let span = GraphemeSpan {
            byte: self.base_byte + start,
            cell: self.cell,
            width,
        };
        self.cell += width;
        (span, text)
    }
}

/// Clip one grapheme span to `[origin, origin+width)` (the proved
/// `strop_kernel::viewport::clip`). `None` when the cluster occupies no
/// cell in the window (zero-width or fully outside); a cluster that is not
/// `complete` is drawn as styled blanks, never half a glyph.
pub fn clip(span: GraphemeSpan, origin: DisplayColumn, width: usize) -> Option<Clip> {
    strop_kernel::viewport::clip(span.cell.get(), span.width, origin.get(), width)
}

/// A laid-out line: grapheme spans in order.
#[derive(Debug, Clone, Default)]
pub struct LineLayout {
    spans: Vec<GraphemeSpan>,
    /// The line's byte length (cursor-at-end needs it).
    pub len_bytes: usize,
    /// Total rendered width in cells.
    pub width: DisplayColumn,
}

impl LineLayout {
    /// Lay out one content line. Tabs expand to stops; control graphemes use
    /// the same visible one-cell replacement as the renderer.
    pub fn build(text: &str, tab: usize) -> Self {
        let mut spans = Vec::new();
        let mut cell = DisplayColumn::new(0);
        for (byte, text) in text.grapheme_indices(true) {
            let width = grapheme_width(text, cell, tab);
            spans.push(GraphemeSpan { byte, cell, width });
            cell += width;
        }
        Self {
            spans,
            len_bytes: text.len(),
            width: cell,
        }
    }

    /// The grapheme spans, in order.
    pub fn spans(&self) -> &[GraphemeSpan] {
        &self.spans
    }

    /// Display cell where a byte offset renders (cursor placement).
    /// A byte mid-cluster maps to the cluster's cell; at/past the end
    /// maps to the line's end cell (vim's virtual cursor position).
    pub fn cell_at_byte(&self, byte: usize) -> DisplayColumn {
        if byte >= self.len_bytes {
            return self.width;
        }
        let next = self.spans.partition_point(|s| s.byte <= byte);
        next.checked_sub(1)
            .map_or(DisplayColumn::new(0), |i| self.spans[i].cell)
    }

    /// Byte offset of the cluster at a display cell (mouse hit-testing,
    /// desired-column). A cell inside a wide cluster maps to its start;
    /// past the end maps to the line's byte length... caller clamps.
    pub fn byte_at_cell(&self, cell: DisplayColumn) -> usize {
        if cell >= self.width {
            return self.len_bytes;
        }
        let next = self.spans.partition_point(|s| s.cell <= cell);
        next.checked_sub(1).map_or(0, |i| self.spans[i].byte)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_tabs_and_unicode_cells() {
        let text = "ab\t界e\u{301}\x1bZ";
        for (tab, cells, width) in [(3, [0, 1, 2, 3, 5, 6, 7], 8), (4, [0, 1, 2, 4, 6, 7, 8], 9)] {
            let layout = LineLayout::build(text, tab);
            assert_eq!(
                layout
                    .spans()
                    .iter()
                    .map(|s| s.cell.get())
                    .collect::<Vec<_>>(),
                cells
            );
            assert_eq!(layout.width.get(), width);
            assert_eq!(layout.cell_at_byte(8).get(), cells[4]);
            assert_eq!(layout.byte_at_cell(DisplayColumn::new(cells[3] + 1)), 3);
            assert_eq!(layout.byte_at_cell(DisplayColumn::new(width)), text.len());
        }
    }

    #[test]
    fn columns_do_not_alias_at_terminal_limit() {
        let text = format!("{}\t界Z", "x".repeat(70_001));
        let layout = LineLayout::build(&text, 4);
        assert_eq!(layout.cell_at_byte(70_002).get(), 70_004);
        assert_eq!(layout.cell_at_byte(70_005).get(), 70_006);
        assert_eq!(layout.byte_at_cell(DisplayColumn::new(70_005)), 70_002);
        assert_eq!(LineLayout::build("x\tZ", 300).cell_at_byte(2).get(), 300);
    }

    /// Every ASCII byte but the tab takes the one cell its printable
    /// form takes.
    #[test]
    fn an_ascii_byte_is_one_cell() {
        for byte in 0u8..128 {
            let text = (byte as char).to_string();
            if byte != b'\t' {
                assert_eq!(
                    grapheme_width(&text, DisplayColumn::new(0), 4),
                    UnicodeWidthStr::width(printable_grapheme(&text)),
                    "{byte:#x}"
                );
            }
        }
    }

    /// The one-byte fast path agrees with the segmenter: every cluster
    /// of seeded random text, across rope chunks, is the cluster
    /// `unicode-segmentation` finds; flags (regional indicators, alone and
    /// paired, after a prepend) included.
    #[test]
    fn rope_clusters_are_the_segmenters_clusters() {
        const PIECES: &[&str] = &[
            "a",
            "Z",
            " ",
            "\t",
            "\r",
            "\n",
            "\r\n",
            "\u{1}",
            "e\u{301}",
            "\u{301}",
            "\u{200d}",
            "🧑\u{200d}🚀",
            "🇩🇪",
            "🇩",
            "界",
            "\u{600}",
            "\u{903}",
            "\u{fe0f}",
            "~",
            "é",
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..300 {
            let mut text = String::new();
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let pieces = (seed % 3000) as usize;
            for _ in 0..pieces {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                text.push_str(PIECES[(seed % PIECES.len() as u64) as usize]);
            }
            let rope = ropey::Rope::from_str(&text);
            let got: Vec<(usize, String)> = RopeGraphemes::new(rope.slice(..), 4)
                .map(|(span, cluster)| (span.byte, cluster.into_owned()))
                .collect();
            let want: Vec<(usize, String)> = text
                .grapheme_indices(true)
                .map(|(byte, cluster)| (byte, cluster.to_owned()))
                .collect();
            assert_eq!(got, want, "{text:?}");
        }
    }

    /// A flag whose two halves land in different rope chunks is one
    /// cluster, whatever came before it.
    #[test]
    fn a_flag_split_between_rope_chunks_is_one_cluster() {
        for before in ["~\u{903}", "a", "\u{600}", "🇩🇪", "🇩", "e\u{301}"] {
            for lead in [700, 1500] {
                let left = format!("{}{before}🇩", "a".repeat(lead));
                let right = format!("🇪🇩🇪x{}", "b".repeat(700));
                let mut rope = ropey::Rope::from_str(&left);
                rope.append(ropey::Rope::from_str(&right));
                let text = format!("{left}{right}");
                assert_eq!(rope.to_string(), text);
                // the seam is a chunk boundary inside the flag
                let mut at = 0;
                let seam = rope.chunks().any(|chunk| {
                    at += chunk.len();
                    at == left.len()
                });
                assert!(seam, "{before:?} {lead}: the flag is not split");
                let got: Vec<String> = RopeGraphemes::new(rope.slice(..), 4)
                    .map(|(_, cluster)| cluster.into_owned())
                    .collect();
                let want: Vec<&str> = text.graphemes(true).collect();
                assert_eq!(got, want, "{before:?} {lead}");
            }
        }
    }

    #[test]
    fn rope_chunk_boundaries_preserve_extended_clusters() {
        let text = format!("{}e{}\t界🧑‍🚀Z", "a".repeat(997), "\u{301}".repeat(2000));
        let rope = ropey::Rope::from_str(&text);
        let got = RopeGraphemes::new(rope.slice(..), 3).collect::<Vec<_>>();
        assert_eq!(
            got[997].0,
            GraphemeSpan {
                byte: 997,
                cell: DisplayColumn::new(997),
                width: 1
            }
        );
        assert_eq!(got[997].1, format!("e{}", "\u{301}".repeat(2000)));
        let tail = got
            .iter()
            .skip(998)
            .map(|(s, t)| (s.cell.get(), s.width, t.as_ref()))
            .collect::<Vec<_>>();
        assert_eq!(
            tail,
            [
                (998, 1, "\t"),
                (999, 2, "界"),
                (1001, 2, "🧑‍🚀"),
                (1003, 1, "Z")
            ]
        );
    }

    #[test]
    fn clipping_preserves_cells_not_partial_glyphs() {
        let span = GraphemeSpan {
            byte: 0,
            cell: DisplayColumn::new(4),
            width: 2,
        };
        assert_eq!(
            clip(span, DisplayColumn::new(5), 4),
            Some(Clip {
                x: 0,
                width: 1,
                complete: false
            })
        );
        assert_eq!(
            clip(span, DisplayColumn::new(3), 2),
            Some(Clip {
                x: 1,
                width: 1,
                complete: false
            })
        );
        assert_eq!(
            clip(span, DisplayColumn::new(3), 3),
            Some(Clip {
                x: 1,
                width: 2,
                complete: true
            })
        );
    }

    #[test]
    fn printable_text_replaces_controls_per_grapheme_and_borrows_otherwise() {
        assert!(matches!(
            printable_text("plain \u{e9}"),
            Cow::Borrowed("plain \u{e9}")
        ));
        assert!(matches!(printable_text(String::from("owned")), Cow::Owned(s) if s == "owned"));
        assert_eq!(printable_text("a\u{1}b"), "a\u{fffd}b");
        assert_eq!(printable_text("\x1b[31m"), "\u{fffd}[31m");
        // a control inside a cluster replaces the whole cluster
        assert_eq!(printable_text("e\u{301}\u{7}x"), "e\u{301}\u{fffd}x");
        assert_eq!(printable_text(""), "");
        assert_eq!(printable_grapheme("\r\n"), "\u{fffd}");
        assert_eq!(printable_grapheme("a"), "a");
    }

    #[test]
    fn text_width_sums_cells_from_the_running_column() {
        assert_eq!(text_width("", 4).get(), 0);
        assert_eq!(text_width("abc", 4).get(), 3);
        assert_eq!(text_width("a\tb", 4).get(), 5);
        assert_eq!(text_width("\t\t", 4).get(), 8);
        assert_eq!(text_width("\u{754c}\u{754c}", 4).get(), 4);
        assert_eq!(text_width("a\u{1}", 4).get(), 2);
        assert_eq!(text_width("ab\tc", 0).get(), 4);
    }
}
