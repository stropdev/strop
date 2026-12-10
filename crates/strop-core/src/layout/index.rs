//! Sparse byte/cell checkpoints. Built on a worker for long lines, then shared
//! with the UI; a seek replays at most one checkpoint interval, not the prefix.
use super::RopeGraphemes;
use crate::id::{ByteOffset, DisplayColumn, LineIndex};
use ropey::RopeSlice;
use std::sync::Arc;

pub const INLINE_LAYOUT_BYTES: usize = 4096;
const CHECKPOINT_GRAPHEMES: usize = 128;

#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct LayoutCheckpoint {
    pub byte: ByteOffset,
    pub cell: DisplayColumn,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LineLayoutIndex {
    pub(crate) checkpoints: Vec<LayoutCheckpoint>,
    pub(crate) bytes: usize,
    pub(crate) tab: usize,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PreparedLineLayout {
    pub line: LineIndex,
    pub index: Arc<LineLayoutIndex>,
}
impl LineLayoutIndex {
    pub fn build(text: RopeSlice<'_>, tab: usize, cancelled: impl Fn() -> bool) -> Option<Self> {
        let mut checkpoints = vec![LayoutCheckpoint::default()];
        let mut end = DisplayColumn::new(0);
        for (count, (span, _)) in RopeGraphemes::new(text, tab).enumerate() {
            if count % CHECKPOINT_GRAPHEMES == 0 {
                if cancelled() {
                    return None;
                }
                if span.byte != 0 {
                    checkpoints.push(LayoutCheckpoint {
                        byte: ByteOffset::new(span.byte),
                        cell: span.cell,
                    });
                }
            }
            end = span.cell + span.width;
        }
        if cancelled() {
            return None;
        }
        if checkpoints
            .last()
            .is_some_and(|point| point.byte.get() != text.len_bytes())
        {
            checkpoints.push(LayoutCheckpoint {
                byte: ByteOffset::new(text.len_bytes()),
                cell: end,
            });
        }
        Some(Self {
            checkpoints,
            bytes: text.len_bytes(),
            tab: tab.max(1),
        })
    }
    pub(crate) fn at_byte(&self, byte: usize, valid: usize) -> LayoutCheckpoint {
        let points = &self.checkpoints[..valid];
        points[points
            .partition_point(|point| point.byte.get() <= byte)
            .saturating_sub(1)]
    }
    pub(crate) fn at_cell(&self, cell: DisplayColumn, valid: usize) -> LayoutCheckpoint {
        let points = &self.checkpoints[..valid];
        points[points
            .partition_point(|point| point.cell <= cell)
            .saturating_sub(1)]
    }
    pub(crate) fn prefix_before(&self, byte: usize, valid: usize) -> usize {
        self.checkpoints[..valid]
            .partition_point(|point| point.byte.get() < byte)
            .max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ropey::Rope;

    fn index_of(text: &str) -> LineLayoutIndex {
        let rope = Rope::from_str(text);
        LineLayoutIndex::build(rope.slice(..), 4, || false).expect("not cancelled")
    }

    fn points(index: &LineLayoutIndex) -> Vec<(usize, usize)> {
        index
            .checkpoints
            .iter()
            .map(|p| (p.byte.get(), p.cell.get()))
            .collect()
    }

    #[test]
    fn a_checkpoint_every_interval_and_one_at_the_end() {
        let index = index_of(&"a".repeat(300));
        assert_eq!(points(&index), [(0, 0), (128, 128), (256, 256), (300, 300)]);
        assert_eq!((index.bytes, index.tab), (300, 4));
        // a line that ends on no interval still closes with its end
        assert_eq!(points(&index_of("abc")), [(0, 0), (3, 3)]);
        // the empty line is its start alone, never a duplicate
        assert_eq!(points(&index_of("")), [(0, 0)]);
        // a tab width of zero reads as one
        let rope = Rope::from_str("a");
        let zero = LineLayoutIndex::build(rope.slice(..), 0, || false).unwrap();
        assert_eq!(zero.tab, 1);
    }

    #[test]
    fn a_cancelled_build_gives_nothing() {
        let rope = Rope::from_str(&"a".repeat(300));
        assert!(LineLayoutIndex::build(rope.slice(..), 4, || true).is_none());
        // cancelled only once the walk is over
        let calls = std::cell::Cell::new(0);
        let late = || {
            calls.set(calls.get() + 1);
            calls.get() > 3
        };
        assert!(LineLayoutIndex::build(rope.slice(..), 4, late).is_none());
    }

    #[test]
    fn seeks_land_on_the_checkpoint_at_or_before() {
        let index = index_of(&"a".repeat(300));
        let all = index.checkpoints.len();
        let at = |byte| index.at_byte(byte, all).byte.get();
        assert_eq!(
            (at(0), at(127), at(128), at(129), at(299), at(300)),
            (0, 0, 128, 128, 256, 300)
        );
        let cell = |column| index.at_cell(DisplayColumn::new(column), all).cell.get();
        assert_eq!(
            (cell(0), cell(127), cell(128), cell(200), cell(300)),
            (0, 0, 128, 128, 300)
        );
        // only the checkpoints known so far are considered
        assert_eq!(index.at_byte(300, 2).byte.get(), 128);
        assert_eq!(index.at_cell(DisplayColumn::new(300), 2).cell.get(), 128);
    }

    #[test]
    fn the_prefix_before_a_byte_counts_checkpoints_strictly_before_it() {
        let index = index_of(&"a".repeat(300));
        let all = index.checkpoints.len();
        assert_eq!(index.prefix_before(0, all), 1);
        assert_eq!(index.prefix_before(1, all), 1);
        assert_eq!(index.prefix_before(128, all), 1);
        assert_eq!(index.prefix_before(129, all), 2);
        assert_eq!(index.prefix_before(300, all), 3);
        assert_eq!(index.prefix_before(301, all), 4);
    }
}
