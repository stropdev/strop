//! Per-buffer presentation cache. Edits keep only proven unchanged prefixes;
//! worker results install only at their exact revision. Text remains the rope.
use super::Buffer;
use crate::id::{BufferRevision, DisplayColumn, LineIndex};
use crate::layout::{
    LayoutCheckpoint, LineLayoutIndex, PreparedLineLayout, RopeGraphemes, INLINE_LAYOUT_BYTES,
};
use crate::InputEdit;
use std::cell::RefCell;
use std::sync::Arc;

struct CachedLine {
    line: LineIndex,
    index: Arc<LineLayoutIndex>,
    valid: usize,
}
#[derive(Default)]
pub(super) struct LineLayouts {
    entries: RefCell<Vec<CachedLine>>,
}
impl Buffer {
    pub fn prepare_line_layout(
        &self,
        line: LineIndex,
        tab: usize,
        cancelled: impl Fn() -> bool,
    ) -> Option<PreparedLineLayout> {
        let text = self
            .text()
            .byte_slice(self.line_start(line)..self.line_end(line));
        if text.len_bytes() <= INLINE_LAYOUT_BYTES {
            return None;
        }
        LineLayoutIndex::build(text, tab, cancelled).map(|index| PreparedLineLayout {
            line,
            index: Arc::new(index),
        })
    }

    pub fn install_line_layouts(
        &mut self,
        revision: BufferRevision,
        layouts: &[PreparedLineLayout],
    ) -> bool {
        if revision != self.revision() {
            return false;
        }
        for layout in layouts {
            if layout.line.get() >= self.len_lines()
                || layout.index.bytes != self.line_end(layout.line) - self.line_start(layout.line)
                || layout.index.checkpoints.is_empty()
                || layout.index.checkpoints[0].byte.get() != 0
                || layout.index.checkpoints[0].cell.get() != 0
                || layout.index.checkpoints.windows(2).any(|points| {
                    points[0].byte >= points[1].byte || points[0].cell > points[1].cell
                })
                || layout
                    .index
                    .checkpoints
                    .last()
                    .is_some_and(|point| point.byte.get() > layout.index.bytes)
            {
                return false;
            }
        }
        let entries = self.line_layouts.entries.get_mut();
        for layout in layouts {
            let value = CachedLine {
                line: layout.line,
                index: layout.index.clone(),
                valid: layout.index.checkpoints.len(),
            };
            if let Some(entry) = entries
                .iter_mut()
                .find(|entry| entry.line == layout.line && entry.index.tab == layout.index.tab)
            {
                *entry = value;
            } else {
                const CACHED_LINES: usize = 256;
                if entries.len() == CACHED_LINES {
                    entries.remove(0);
                }
                entries.push(value);
            }
        }
        true
    }

    pub(super) fn invalidate_line_layouts(&mut self, edit: &InputEdit) {
        let same_line = edit.start_point.0 == edit.old_end_point.0
            && edit.start_point.0 == edit.new_end_point.0;
        self.line_layouts.entries.get_mut().retain_mut(|entry| {
            if entry.line.get() < edit.start_point.0 {
                return true;
            }
            if !same_line {
                return false;
            }
            if entry.line.get() == edit.start_point.0 {
                entry.valid = entry.index.prefix_before(edit.start_point.1, entry.valid);
            }
            true
        });
    }

    pub fn layout_checkpoint(
        &self,
        line: LineIndex,
        origin: DisplayColumn,
        tab: usize,
    ) -> Option<LayoutCheckpoint> {
        let entries = self.line_layouts.entries.borrow();
        if let Some(entry) = entries
            .iter()
            .find(|entry| entry.line == line && entry.index.tab == tab.max(1))
        {
            let checkpoint = entry.index.at_cell(origin, entry.valid);
            if entry.valid == entry.index.checkpoints.len()
                || origin.get().saturating_sub(checkpoint.cell.get()) <= INLINE_LAYOUT_BYTES
            {
                return Some(checkpoint);
            }
        }
        (origin.get() == 0 || self.line_end(line) - self.line_start(line) <= INLINE_LAYOUT_BYTES)
            .then_some(LayoutCheckpoint::default())
    }

    /// The grapheme covering a screen cell, or the last grapheme of a short
    /// line. Visual and Insert can instead land on the byte just past its text.
    pub fn byte_at_cell(
        &self,
        line: usize,
        cell: DisplayColumn,
        tab: usize,
        allow_eol: bool,
    ) -> usize {
        let start = self.line_start(line);
        let end = self.line_end(line);
        let checkpoint = |cell| {
            self.layout_checkpoint(line.into(), cell, tab)
                .unwrap_or_default()
        };
        let mut point = checkpoint(cell);
        if start + point.byte.get() == end {
            if allow_eol || start == end {
                return end;
            }
            point = checkpoint(point.cell.saturating_sub(1));
        }
        let mut last = start;
        let text = self.text().byte_slice(start..end);
        for (span, _) in RopeGraphemes::from_checkpoint(text, tab, point) {
            last = start + span.byte;
            if span.cell + span.width > cell {
                return last;
            }
        }
        if allow_eol {
            end
        } else {
            last
        }
    }

    pub fn try_cell_col_with_tab(&self, offset: usize, tab: usize) -> Option<DisplayColumn> {
        let (text, byte, point, indexed) = self.column_probe(offset, tab);
        if !indexed && byte.saturating_sub(point.byte.get()) > INLINE_LAYOUT_BYTES {
            return None;
        }
        Some(scan_column(text, byte, tab, point))
    }

    /// The column with no bound on the scan: it always completes, so there
    /// is no "refused" outcome to represent.
    pub(super) fn column_from_layout(&self, offset: usize, tab: usize) -> DisplayColumn {
        let (text, byte, point, _) = self.column_probe(offset, tab);
        scan_column(text, byte, tab, point)
    }

    /// The line text, the byte of `offset` in it, the checkpoint the scan
    /// can resume from, and whether the line's index covers `byte`.
    fn column_probe(
        &self,
        offset: usize,
        tab: usize,
    ) -> (ropey::RopeSlice<'_>, usize, LayoutCheckpoint, bool) {
        let offset = offset.min(self.len_bytes());
        let line = LineIndex::new(self.line_of(offset));
        let start = self.line_start(line);
        let text = self.text().byte_slice(start..self.line_end(line));
        let byte = offset.saturating_sub(start).min(text.len_bytes());
        let (point, indexed) = self
            .line_layouts
            .entries
            .borrow()
            .iter()
            .find(|entry| entry.line == line && entry.index.tab == tab.max(1))
            .map_or((LayoutCheckpoint::default(), false), |entry| {
                (
                    entry.index.at_byte(byte, entry.valid),
                    entry.valid == entry.index.checkpoints.len(),
                )
            });
        (text, byte, point, indexed)
    }
}

fn scan_column(
    text: ropey::RopeSlice<'_>,
    byte: usize,
    tab: usize,
    point: LayoutCheckpoint,
) -> DisplayColumn {
    let mut end = point.cell;
    for (span, cluster) in RopeGraphemes::from_checkpoint(text, tab, point) {
        if byte < span.byte + cluster.len() {
            return span.cell;
        }
        end = span.cell + span.width;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{id::ByteOffset, layout::LineLayout, Range};

    fn warm(buffer: &mut Buffer, line: usize, tab: usize) -> PreparedLineLayout {
        let layout = buffer
            .prepare_line_layout(LineIndex::new(line), tab, || false)
            .unwrap();
        assert!(buffer.install_line_layouts(buffer.revision(), std::slice::from_ref(&layout)));
        layout
    }

    #[test]
    fn indexed_unicode_cells_and_byte_offsets_match_the_frozen_line() {
        let source = format!("{}\t界👩‍💻e\u{301} tail", "ab".repeat(4096));
        let mut buffer = Buffer::from_text(&source);
        warm(&mut buffer, 0, 4);
        let plain = Buffer::from_snapshot(buffer.snapshot());
        for (byte, _) in source.char_indices().filter(|(byte, _)| *byte >= 8192) {
            assert_eq!(
                buffer.try_cell_col_with_tab(byte, 4),
                Some(plain.cell_col_with_tab(byte, 4))
            );
        }
        let origin = DisplayColumn::new(8196);
        let checkpoint = buffer
            .layout_checkpoint(LineIndex::new(0), origin, 4)
            .unwrap();
        let text = buffer.text().slice(..);
        let indexed: Vec<_> = RopeGraphemes::from_checkpoint(text, 4, checkpoint)
            .filter(|(span, _)| span.cell >= origin)
            .map(|(span, text)| (span.byte, span.cell, text.into_owned()))
            .collect();
        let expected: Vec<_> = RopeGraphemes::new(text, 4)
            .filter(|(span, _)| span.cell >= origin)
            .map(|(span, text)| (span.byte, span.cell, text.into_owned()))
            .collect();
        assert_eq!(indexed, expected);
    }

    #[test]
    fn edits_keep_only_proven_prefixes_and_reject_old_publications() {
        let mut buffer = Buffer::from_text(&format!("{}\t界end", "a".repeat(8192)));
        let old_revision = buffer.revision();
        let old = warm(&mut buffer, 0, 4);
        buffer.edit().insert(ByteOffset::new(8196), "Z").unwrap();
        assert!(!buffer.install_line_layouts(old_revision, &[old]));
        let byte = buffer.len_bytes();
        let fresh = Buffer::from_snapshot(buffer.snapshot());
        assert_eq!(
            buffer.try_cell_col_with_tab(byte, 4),
            Some(fresh.cell_col_with_tab(byte, 4))
        );
        buffer
            .edit()
            .replace(Range::charwise(0usize, 1usize), "\t")
            .unwrap();
        // A distant changed prefix cannot silently reuse its former cells.
        assert!(buffer.try_cell_col_with_tab(byte, 4).is_none());
        warm(&mut buffer, 0, 4);
        let fresh = Buffer::from_snapshot(buffer.snapshot());
        assert_eq!(
            buffer.try_cell_col_with_tab(byte, 4),
            Some(fresh.cell_col_with_tab(byte, 4))
        );
    }

    fn indexed(index: &LineLayoutIndex) -> Vec<(usize, usize)> {
        index
            .checkpoints
            .iter()
            .map(|p| (p.byte.get(), p.cell.get()))
            .collect()
    }

    fn with_points(
        base: &LineLayoutIndex,
        points: &[(usize, usize)],
        bytes: usize,
    ) -> LineLayoutIndex {
        LineLayoutIndex {
            checkpoints: points
                .iter()
                .map(|&(byte, cell)| LayoutCheckpoint {
                    byte: ByteOffset::new(byte),
                    cell: DisplayColumn::new(cell),
                })
                .collect(),
            bytes,
            tab: base.tab,
        }
    }

    fn prepared(line: usize, index: LineLayoutIndex) -> PreparedLineLayout {
        PreparedLineLayout {
            line: LineIndex::new(line),
            index: Arc::new(index),
        }
    }

    #[test]
    fn only_well_formed_layouts_are_installed() {
        let mut buffer = Buffer::from_text(&"a".repeat(5000));
        let good = buffer
            .prepare_line_layout(LineIndex::new(0), 4, || false)
            .unwrap();
        assert!(indexed(&good.index).len() > 2);
        let base = &*good.index;
        let bad = |buffer: &mut Buffer, layout: PreparedLineLayout| {
            let revision = buffer.revision();
            assert!(!buffer.install_line_layouts(revision, &[layout]));
            assert!(buffer.line_layouts.entries.borrow().is_empty());
        };
        // a line the buffer does not have
        bad(
            &mut buffer,
            prepared(1, with_points(base, &[(0, 0), (5000, 5000)], 5000)),
        );
        // a length that is not the line's
        bad(
            &mut buffer,
            prepared(0, with_points(base, &[(0, 0), (4999, 4999)], 4999)),
        );
        bad(
            &mut buffer,
            prepared(0, with_points(base, &[(0, 0), (5000, 5000)], 5001)),
        );
        // no checkpoints, or a first one that is not the start
        bad(&mut buffer, prepared(0, with_points(base, &[], 5000)));
        bad(
            &mut buffer,
            prepared(0, with_points(base, &[(1, 0), (5000, 5000)], 5000)),
        );
        bad(
            &mut buffer,
            prepared(0, with_points(base, &[(0, 1), (5000, 5000)], 5000)),
        );
        // bytes must strictly rise, cells never fall
        bad(
            &mut buffer,
            prepared(
                0,
                with_points(base, &[(0, 0), (100, 100), (100, 120)], 5000),
            ),
        );
        bad(
            &mut buffer,
            prepared(
                0,
                with_points(base, &[(0, 0), (200, 100), (100, 120)], 5000),
            ),
        );
        bad(
            &mut buffer,
            prepared(0, with_points(base, &[(0, 0), (100, 100), (200, 99)], 5000)),
        );
        // one that runs past the line
        bad(
            &mut buffer,
            prepared(0, with_points(base, &[(0, 0), (5001, 5001)], 5000)),
        );
        // equal cells (zero-width clusters) are fine, and so is a last point inside the line
        let revision = buffer.revision();
        let wide = prepared(
            0,
            with_points(base, &[(0, 0), (100, 100), (200, 100), (4000, 4000)], 5000),
        );
        assert!(buffer.install_line_layouts(revision, &[wide]));
        // a stale revision installs nothing
        let mut other = Buffer::from_text(&"a".repeat(5000));
        let stale = other.revision();
        other.edit().insert(ByteOffset::new(0), "x").unwrap();
        assert!(!other.install_line_layouts(stale, std::slice::from_ref(&good)));
    }

    #[test]
    fn a_line_is_cached_once_per_tab_width() {
        let mut buffer = Buffer::from_text(&format!("{}\n{}", "a".repeat(5000), "b".repeat(5000)));
        let first = |tab| {
            buffer
                .prepare_line_layout(LineIndex::new(0), tab, || false)
                .unwrap()
        };
        let second = buffer
            .prepare_line_layout(LineIndex::new(1), 4, || false)
            .unwrap();
        let (four, eight) = (first(4), first(8));
        let revision = buffer.revision();
        assert!(buffer.install_line_layouts(revision, &[four.clone(), eight, second]));
        assert_eq!(buffer.line_layouts.entries.borrow().len(), 3);
        // the same line and width replaces its entry
        assert!(buffer.install_line_layouts(revision, &[four]));
        assert_eq!(buffer.line_layouts.entries.borrow().len(), 3);
        for (line, tab) in [(0, 4), (0, 8), (1, 4)] {
            assert!(buffer
                .layout_checkpoint(LineIndex::new(line), DisplayColumn::new(2000), tab)
                .is_some_and(|p| p.cell.get() == 1920));
        }
        // no entry for a width never installed, and a long line has no cheap start
        assert!(buffer
            .layout_checkpoint(LineIndex::new(1), DisplayColumn::new(2000), 8)
            .is_none());
        // the cache holds 256 lines, oldest out first
        let many = "c".repeat(4200);
        let text = vec![many.as_str(); 258].join("\n");
        let mut big = Buffer::from_text(&text);
        let layouts: Vec<_> = (0..258)
            .map(|line| {
                big.prepare_line_layout(LineIndex::new(line), 4, || false)
                    .unwrap()
            })
            .collect();
        let revision = big.revision();
        assert!(big.install_line_layouts(revision, &layouts));
        let kept: Vec<usize> = big
            .line_layouts
            .entries
            .borrow()
            .iter()
            .map(|e| e.line.get())
            .collect();
        assert_eq!(kept.len(), 256);
        assert_eq!((kept[0], kept[255]), (2, 257));
    }

    /// Cached lines 0, 1 and 2, each 5000 cells; their `valid` counts.
    fn three_lines() -> Buffer {
        let line = "a".repeat(5000);
        let mut buffer = Buffer::from_text(&format!("{line}\n{line}\n{line}"));
        let layouts: Vec<_> = (0..3)
            .map(|n| {
                buffer
                    .prepare_line_layout(LineIndex::new(n), 4, || false)
                    .unwrap()
            })
            .collect();
        let revision = buffer.revision();
        assert!(buffer.install_line_layouts(revision, &layouts));
        buffer
    }

    fn valids(buffer: &Buffer) -> Vec<(usize, usize)> {
        buffer
            .line_layouts
            .entries
            .borrow()
            .iter()
            .map(|e| (e.line.get(), e.valid))
            .collect()
    }

    #[test]
    fn an_edit_inside_one_line_trims_only_that_lines_prefix() {
        let mut buffer = three_lines();
        let full = valids(&buffer)[0].1;
        // byte 1000 of line 1: its checkpoints before it (0, 128, .. 896) stay
        buffer
            .edit()
            .insert(ByteOffset::new(5001 + 1000), "Z")
            .unwrap();
        assert_eq!(valids(&buffer), [(0, full), (1, 8), (2, full)]);
        // at the very start of a line only the first checkpoint stays
        let mut buffer = three_lines();
        buffer.edit().insert(ByteOffset::new(5001), "Z").unwrap();
        assert_eq!(valids(&buffer), [(0, full), (1, 1), (2, full)]);
        // a replacement of equal length inside one line is the same
        let mut buffer = three_lines();
        buffer
            .edit()
            .replace(Range::charwise(2000usize, 2001usize), "Q")
            .unwrap();
        assert_eq!(valids(&buffer), [(0, 16), (1, full), (2, full)]);
    }

    #[test]
    fn an_edit_that_changes_the_line_count_drops_that_line_and_all_after() {
        let mut buffer = three_lines();
        let full = valids(&buffer)[0].1;
        buffer
            .edit()
            .insert(ByteOffset::new(5001 + 10), "\n")
            .unwrap();
        assert_eq!(valids(&buffer), [(0, full)]);
        let mut buffer = three_lines();
        buffer
            .edit()
            .replace(Range::charwise(5000usize, 5001usize), "")
            .unwrap();
        // the first line is the edit's own line: it is joined to the next
        assert_eq!(valids(&buffer), []);
        let mut buffer = three_lines();
        buffer.edit().insert(ByteOffset::new(0), "x\n").unwrap();
        assert_eq!(valids(&buffer), []);
    }

    #[test]
    fn the_checkpoint_for_a_cell_is_the_nearest_valid_one() {
        let mut buffer = Buffer::from_text(&"a".repeat(20_000));
        warm(&mut buffer, 0, 4);
        let at = |buffer: &Buffer, origin: usize, tab: usize| {
            buffer
                .layout_checkpoint(LineIndex::new(0), DisplayColumn::new(origin), tab)
                .map(|p| (p.byte.get(), p.cell.get()))
        };
        assert_eq!(at(&buffer, 5000, 4), Some((4992, 4992)));
        assert_eq!(at(&buffer, 4992, 4), Some((4992, 4992)));
        assert_eq!(at(&buffer, 4991, 4), Some((4864, 4864)));
        assert_eq!(at(&buffer, 19_999, 4), Some((19_968, 19_968)));
        // a tab width of zero reads as one, and a width not installed has no entry
        assert_eq!(at(&buffer, 5000, 0), None);
        assert_eq!(at(&buffer, 0, 8), Some((0, 0)));
        let mut one = Buffer::from_text(&"a".repeat(20_000));
        warm(&mut one, 0, 1);
        assert_eq!(at(&one, 5000, 0), Some((4992, 4992)));
        // after an edit at byte 1000 only checkpoints up to 896 are proven; the
        // nearest is used while it is within an inline line's reach of the cell
        buffer.edit().insert(ByteOffset::new(1000), "Z").unwrap();
        assert_eq!(at(&buffer, 896, 4), Some((896, 896)));
        assert_eq!(at(&buffer, 896 + 4096, 4), Some((896, 896)));
        assert_eq!(at(&buffer, 896 + 4097, 4), None);
        assert_eq!(at(&buffer, 0, 4), Some((0, 0)));
        // with nothing cached, only the start or a short line has a cheap start
        let cold = Buffer::from_text(&format!("{}\n{}", "a".repeat(20_000), "b".repeat(4096)));
        let on = |line, origin| {
            cold.layout_checkpoint(LineIndex::new(line), DisplayColumn::new(origin), 4)
                .map(|p| p.cell.get())
        };
        assert_eq!(
            (on(0, 0), on(0, 1), on(1, 3000), on(1, 0)),
            (Some(0), None, Some(0), Some(0))
        );
        let edge = Buffer::from_text(&"a".repeat(4097));
        assert!(edge
            .layout_checkpoint(LineIndex::new(0), DisplayColumn::new(9), 4)
            .is_none());
    }

    /// What a cell maps to, from the line laid out in one piece.
    fn cell_to_byte(text: &str, cell: usize, tab: usize, allow_eol: bool) -> usize {
        let layout = LineLayout::build(text, tab);
        if cell < layout.width.get() {
            return layout.byte_at_cell(DisplayColumn::new(cell));
        }
        match (allow_eol || text.is_empty(), layout.spans().last()) {
            (true, _) | (_, None) => text.len(),
            (false, Some(last)) => last.byte,
        }
    }

    #[test]
    fn a_cell_maps_to_the_same_byte_with_or_without_the_index() {
        let long = format!("{}\t\u{754c}e\u{301}z", "ab".repeat(2500));
        let lines = ["ab\t\u{754c}c", long.as_str(), "", "x", "\u{754c}\u{754c}"];
        let text = lines.join("\n");
        for tab in [4, 3] {
            let cold = Buffer::from_text(&text);
            let mut warmed = Buffer::from_text(&text);
            warm(&mut warmed, 1, tab);
            for (number, line) in lines.iter().enumerate() {
                let width = LineLayout::build(line, tab).width.get();
                let dense = width < 100;
                let cells =
                    (0..width + 4).filter(|c| dense || c % 61 == 0 || *c < 12 || *c + 12 > width);
                for cell in cells.chain([width + 5000]) {
                    for allow_eol in [false, true] {
                        let want = cell_to_byte(line, cell, tab, allow_eol);
                        for buffer in [&cold, &warmed] {
                            let got = buffer.byte_at_cell(
                                number,
                                DisplayColumn::new(cell),
                                tab,
                                allow_eol,
                            ) - buffer.line_start(number);
                            assert_eq!(
                                got, want,
                                "line {number} cell {cell} eol {allow_eol} tab {tab}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_far_column_is_refused_unless_indexed_or_unbounded() {
        let text = "a".repeat(20_000);
        let mut buffer = Buffer::from_text(&text);
        // with no index, 4096 bytes from the start is the limit
        assert_eq!(
            buffer.try_cell_col_with_tab(4096, 4).map(|c| c.get()),
            Some(4096)
        );
        assert_eq!(buffer.try_cell_col_with_tab(4097, 4), None);
        assert_eq!(buffer.column_from_layout(4097, 4).get(), 4097);
        assert_eq!(buffer.try_cell_col_with_tab(0, 4).map(|c| c.get()), Some(0));
        warm(&mut buffer, 0, 4);
        assert_eq!(
            buffer.try_cell_col_with_tab(19_999, 4).map(|c| c.get()),
            Some(19_999)
        );
        assert_eq!(
            buffer.try_cell_col_with_tab(20_000, 4).map(|c| c.get()),
            Some(20_000)
        );
        // a width the index was not built for is no index
        assert_eq!(buffer.try_cell_col_with_tab(19_999, 8), None);
        // partly proven: nearest valid checkpoint within reach is fine, beyond is not
        buffer.edit().insert(ByteOffset::new(1000), "Z").unwrap();
        assert_eq!(
            buffer.try_cell_col_with_tab(896 + 4096, 4).map(|c| c.get()),
            Some(896 + 4096)
        );
        assert_eq!(buffer.try_cell_col_with_tab(896 + 4097, 4), None);
        // a byte past the buffer is its end
        assert_eq!(
            Buffer::from_text("ab")
                .try_cell_col_with_tab(99, 4)
                .map(|c| c.get()),
            Some(2)
        );
    }
}
