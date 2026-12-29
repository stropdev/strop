//! Selection sets (many-selections and pending-key cards RFCs, 2026-11-29):
//! merging the ranges of a selection set, placing every cursor after a batch
//! of edits, and choosing the innermost of several ranges around a span.
//! `SelectionSet` merges itself with `merge` after every change, the
//! mirrored insert and a command run at each cursor place their cursors
//! with `offsets`, a put at several cursors picks each cursor's text with
//! `piece`, and the nearest-pair surround (`m` as the pair) picks its pair
//! with `innermost`.
//!
//! Proved (proofs/Kernel/Selections.lean):
//!
//! - `merge` writes the merge of ranges sorted by start: the output starts
//!   strictly ascend and each range ends by the next one's start; every input
//!   lies inside one output range and every output byte inside some input;
//!   an input that starts at or after the end of every input before it, and
//!   after the previous one's start, starts an output range of its own; the
//!   returned index names the output range holding the primary; merging the
//!   output again changes nothing, and the output is a batch
//!   `validate_batch` accepts;
//! - `offsets` gives each edit of an accepted batch its start once the whole
//!   batch is applied: its old start plus what the edits before it added,
//!   minus what they removed, which is exactly where `map_through_edits`
//!   takes that start through the edits before it applied back to front,
//!   and a cursor any distance past that start moves with it: a command run
//!   at every cursor, last first, lands each cursor that far past its run's
//!   new start;
//! - `piece` gives every cursor its own piece of a register exactly when
//!   the register holds one piece per cursor, and the whole text otherwise;
//! - `innermost` returns the first of the shortest ranges that hold a span
//!   (strictly longer than it when asked), and nothing exactly when no range
//!   qualifies.

/// Merge `sorted` ranges (ascending by start, each start <= end) into
/// `out`: a range joins the one before it when it starts inside it or at
/// its start. Returns how many ranges `out` holds and which of them holds
/// `sorted[primary]`. Ranges that only touch stay apart. Only the first
/// `out.len()` ranges are read, so `out` should be as long as `sorted`.
pub fn merge(
    sorted: &[(usize, usize)],
    primary: usize,
    out: &mut [(usize, usize)],
) -> (usize, usize) {
    let mut count = 0;
    let mut held = 0;
    let mut k = 0;
    while k < sorted.len() && k < out.len() {
        let range = sorted[k];
        // the range joins the last output range when it starts inside it
        // or at its start
        let mut joins = false;
        if count > 0 {
            let last = out[count - 1];
            if range.0 < last.1 || range.0 == last.0 {
                joins = true;
            }
        }
        if joins {
            let last = out[count - 1];
            if range.1 > last.1 {
                out[count - 1] = (last.0, range.1);
            }
        } else {
            out[count] = range;
            count += 1;
        }
        if k == primary {
            held = count - 1;
        }
        k += 1;
    }
    (count, held)
}

/// Where each edit of a batch starts once the whole batch is applied.
/// `edits` are `(start, end, new_len)`, ascending and apart (a batch
/// `validate_batch` accepted); `out[k]` receives edit `k`'s new start.
/// Saturating arithmetic keeps the function total; on an accepted batch
/// of one buffer nothing saturates.
pub fn offsets(edits: &[(usize, usize, usize)], out: &mut [usize]) {
    let mut added: usize = 0;
    let mut removed: usize = 0;
    let mut k = 0;
    while k < edits.len() && k < out.len() {
        let edit = edits[k];
        out[k] = edit.0.saturating_add(added).saturating_sub(removed);
        added = added.saturating_add(edit.2);
        removed = removed.saturating_add(edit.1.saturating_sub(edit.0));
        k += 1;
    }
}

/// Map a zero-width span `(at, at)` through a sequence of applied journal
/// edits `(start, old_end, new_end)` with `grow_at_end = true`.
fn span_through_journal(at: usize, journal: &[(usize, usize, usize)]) -> (usize, usize) {
    let mut left = at;
    let mut right = at;
    let mut k = 0;
    while k < journal.len() {
        let edit = journal[k];
        let mapped = crate::editmap::map_span(left, right, edit.0, edit.1, edit.2, true);
        left = mapped.0;
        right = mapped.1;
        k += 1;
    }
    (left, right)
}

/// Remap one cursor/anchor position `old` after a mirrored batch of
/// indentation/insert edits (`#513`, `POS-10`).
///
/// - `journal`: applied `(start, old_end, new_end)` edits in application order.
/// - `cursors`: `(old_cursor, edit_start, landing)` records for the mirrored edits.
///
/// If `old` matches the first entry `cursors[k].0`, it lands at
/// `left + landing` where `(left, _)` is `cursors[k].1` mapped through `journal`.
/// Otherwise it lands at `right` where `(_, right)` is `old` mapped through `journal`.
pub fn remap_after_inserts(
    old: usize,
    journal: &[(usize, usize, usize)],
    cursors: &[(usize, usize, usize)],
) -> usize {
    let mut k = 0;
    while k < cursors.len() {
        let entry = cursors[k];
        if entry.0 == old {
            let (left, _) = span_through_journal(entry.1, journal);
            return left.saturating_add(entry.2);
        }
        k += 1;
    }
    let (_, right) = span_through_journal(old, journal);
    right
}

/// Which piece of a register cursor `k` of `cursors` puts (many-selections
/// RFC §4): a register yanked from as many cursors as there are now gives
/// each cursor its own piece, in order; any other count puts the whole
/// text at every cursor (`None`).
pub fn piece(pieces: usize, cursors: usize, k: usize) -> Option<usize> {
    if pieces == cursors && k < cursors {
        Some(k)
    } else {
        None
    }
}

/// Among `ranges`, the shortest one that holds `start..end` and, when
/// `strict`, is longer than it. The first of equals.
pub fn innermost(
    ranges: &[(usize, usize)],
    start: usize,
    end: usize,
    strict: bool,
) -> Option<usize> {
    let mut best = ranges.len();
    let mut best_len = 0;
    let mut k = 0;
    while k < ranges.len() {
        let range = ranges[k];
        if qualifies(range, start, end, strict) {
            let len = range.1 - range.0;
            if best == ranges.len() || len < best_len {
                best = k;
                best_len = len;
            }
        }
        k += 1;
    }
    if best < ranges.len() {
        Some(best)
    } else {
        None
    }
}

/// Whether `range` holds `start..end` and, when `strict`, is longer than it.
fn qualifies(range: (usize, usize), start: usize, end: usize, strict: bool) -> bool {
    if range.0 > start || start > end || end > range.1 {
        return false;
    }
    !strict || range.0 < start || end < range.1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(
        sorted: &[(usize, usize)],
        primary: usize,
    ) -> (alloc::vec::Vec<(usize, usize)>, usize) {
        let mut out = alloc::vec![(0, 0); sorted.len()];
        let (count, held) = merge(sorted, primary, &mut out);
        out.truncate(count);
        (out, held)
    }

    #[test]
    fn ranges_that_meet_become_one() {
        // two cursors on one byte, a cursor inside a selection, a chain
        assert_eq!(
            merged(&[(0, 0), (0, 0), (4, 4)], 1),
            (alloc::vec![(0, 0), (4, 4)], 0)
        );
        assert_eq!(
            merged(&[(0, 10), (2, 3), (5, 6)], 2),
            (alloc::vec![(0, 10)], 0)
        );
        assert_eq!(
            merged(&[(0, 4), (2, 6), (5, 9)], 2),
            (alloc::vec![(0, 9)], 0)
        );
        // a cursor at a selection's start joins it, one at its end does not
        assert_eq!(merged(&[(4, 4), (4, 8)], 0), (alloc::vec![(4, 8)], 0));
        assert_eq!(
            merged(&[(0, 4), (4, 4), (4, 6)], 0),
            (alloc::vec![(0, 4), (4, 6)], 0)
        );
        // the primary's range moves with the merge
        assert_eq!(merged(&[(0, 2), (1, 3), (7, 8), (8, 9)], 3).1, 2);
        assert_eq!(merged(&[], 0), (alloc::vec![], 0));
    }

    #[test]
    fn merging_twice_changes_nothing() {
        let (once, _) = merged(&[(0, 3), (1, 1), (3, 5), (5, 5), (9, 12), (10, 20)], 0);
        assert_eq!(merged(&once, 0).0, once);
    }

    #[test]
    fn offsets_place_each_edit_after_the_batch() {
        // delete 0..4, replace 6..8 with 3 bytes, insert 2 bytes at 10
        let edits = [(0, 4, 0), (6, 8, 3), (10, 10, 2)];
        let mut out = [0; 3];
        offsets(&edits, &mut out);
        assert_eq!(out, [0, 2, 7]);
        // the one pass equals the fold over the edits before, back to front
        for k in 0..edits.len() {
            let journal: alloc::vec::Vec<_> = edits[..k]
                .iter()
                .rev()
                .map(|&(start, end, len)| (start, end, start + len))
                .collect();
            assert_eq!(
                crate::editmap::map_through_edits(edits[k].0, &journal),
                out[k]
            );
        }
    }

    #[test]
    fn each_cursor_gets_its_own_piece_only_when_the_counts_match() {
        assert_eq!(piece(3, 3, 0), Some(0));
        assert_eq!(piece(3, 3, 2), Some(2));
        assert_eq!(piece(3, 3, 3), None);
        assert_eq!(piece(2, 3, 1), None);
        assert_eq!(piece(1, 1, 0), Some(0));
    }

    #[test]
    fn the_innermost_range_holds_the_span() {
        let pairs = [(0, 20), (2, 10), (4, 8), (4, 8), (12, 14)];
        assert_eq!(innermost(&pairs, 5, 6, false), Some(2));
        assert_eq!(innermost(&pairs, 4, 8, false), Some(2));
        assert_eq!(innermost(&pairs, 4, 8, true), Some(1));
        assert_eq!(innermost(&pairs, 11, 12, false), Some(0));
        assert_eq!(innermost(&pairs, 0, 20, true), None);
        assert_eq!(innermost(&pairs, 6, 5, false), None);
        assert_eq!(innermost(&[], 0, 0, false), None);
    }

    #[test]
    fn merging_reads_only_what_both_slices_hold() {
        let sorted = [(0, 2), (2, 4), (3, 6)];
        // an output longer than the input is not read past the input
        let mut out = [(9, 9); 5];
        assert_eq!(merge(&sorted, 2, &mut out), (2, 1));
        assert_eq!(&out[..2], &[(0, 2), (2, 6)]);
        assert_eq!(&out[2..], &[(9, 9); 3]);
        // an output shorter than the input stops the merge there
        let mut out = [(9, 9); 2];
        assert_eq!(merge(&sorted, 0, &mut out), (2, 0));
        assert_eq!(out, [(0, 2), (2, 4)]);
    }

    #[test]
    fn offsets_read_only_what_both_slices_hold() {
        let edits = [(0, 2, 5), (4, 4, 1), (8, 9, 0)];
        let mut out = [99; 5];
        offsets(&edits, &mut out);
        assert_eq!(out, [0, 7, 12, 99, 99]);
        let mut out = [99; 2];
        offsets(&edits, &mut out);
        assert_eq!(out, [0, 7]);
    }

    #[test]
    fn a_strict_search_needs_a_range_longer_on_one_side() {
        // the range starts at the span's start, ends past its end
        assert_eq!(innermost(&[(4, 9)], 4, 8, true), Some(0));
        // the range starts before the span's start, ends at its end
        assert_eq!(innermost(&[(2, 8)], 4, 8, true), Some(0));
        // exactly the span is not strictly longer
        assert_eq!(innermost(&[(4, 8)], 4, 8, true), None);
        assert_eq!(innermost(&[(4, 8)], 4, 8, false), Some(0));
        // a range starting at the span's start holds it
        assert_eq!(innermost(&[(4, 6)], 4, 6, false), Some(0));
        assert_eq!(innermost(&[(5, 9)], 4, 8, false), None);
        // an empty span is held by the range around it, not by a span start
        assert_eq!(innermost(&[(2, 8), (4, 5)], 4, 4, false), Some(1));
        assert_eq!(innermost(&[(2, 8)], 5, 5, true), Some(0));
        assert_eq!(innermost(&[(2, 8)], 5, 4, false), None);
    }

    #[test]
    fn remap_after_inserts_places_matched_cursors_and_shifts_anchors() {
        // Two mirrored indent edits at starts 0 and 10 inserting 4 bytes each,
        // journaled back to front as applied.
        let journal = [(10, 10, 14), (0, 0, 4)];
        let cursors = [(2, 0, 4), (12, 10, 4)];
        // Matched cursors land at mapped edit_start.left + landing.
        assert_eq!(remap_after_inserts(2, &journal, &cursors), 4);
        assert_eq!(remap_after_inserts(12, &journal, &cursors), 18);
        // Unmatched anchor at 0 grows with the insert at 0 (right end = 4).
        assert_eq!(remap_after_inserts(0, &journal, &cursors), 4);
        // Unmatched anchor past both edits shifts by +8.
        assert_eq!(remap_after_inserts(20, &journal, &cursors), 28);
    }
}
