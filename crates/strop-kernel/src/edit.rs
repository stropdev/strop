//! The byte semantics of an edit batch (EDIT-6 to EDIT-8, HIST-3; #510): what
//! text a validated batch of replacements gives, and the journal it leaves.
//! `Buffer::apply_prepared` takes the journal's extents from `journal`,
//! `Buffer::replace_validated` takes a single replacement's from `extent`,
//! and the change review builds the text after a batch with `assemble`.
//! Ropey stays the text store, trusted and checked against `assemble` by a
//! differential test (decision F8).
//!
//! A batch is *validated* when `editmap::validate_batch` accepts it against
//! the base text: starts strictly ascend, every range is in bounds and no
//! range reaches into the next one. Production applies such a batch back to
//! front, so every replacement still addresses base coordinates.
//!
//! Proved (proofs/Kernel/Edit.lean):
//!
//! - `assemble` writes, for a validated batch, the base text with every range
//!   replaced at once, `t[..s0] x0 t[e0..s1] x1 … t[e(n-1)..]` (EDIT-6), and
//!   that text is exactly what applying the replacements one after the other,
//!   last first, leaves; `result_len` is its length;
//! - `journal` has one entry per replacement, in application order (last
//!   first), each `(start, old_end, new_end)` with `new_end = start +` the
//!   replacement's length (EDIT-8);
//! - a byte outside every replaced range is at `map_through_edits` of its
//!   position over that journal afterwards, unchanged (EDIT-7);
//! - undoing the journal's entries in reverse, each by putting back the bytes
//!   it removed, restores the base text byte for byte (HIST-3).
//!
//! None of `extent`, `journal`, `result_len` and `assemble` fails on any input:
//! outputs are caller-sized slices, written only inside them.

/// One replacement of a batch: bytes `start..end` of the base text become the
/// next `len` bytes of the batch's texts. The texts of a batch are passed
/// as one slice, each replacement's after the previous one's (the extraction
/// does not support a reference inside a reference, so a replacement does not
/// hold its text).
#[derive(Clone, Copy, Debug)]
pub struct Replacement {
    pub start: usize,
    pub end: usize,
    pub len: usize,
}

/// What one applied replacement of `inserted` bytes over `start..end` leaves
/// in the journal: `(start, old_end, new_end)`.
pub fn extent(start: usize, end: usize, inserted: usize) -> (usize, usize, usize) {
    (start, end, start.saturating_add(inserted))
}

/// Write the journal of `batch` applied back to front: `out[j]` is the extent
/// of the `j`-th replacement applied, the batch's last first. Only
/// `out.len()` entries are written, so `out` should be as long as `batch`.
pub fn journal(batch: &[Replacement], out: &mut [(usize, usize, usize)]) {
    let mut j = 0;
    while j < batch.len() && j < out.len() {
        let replacement = batch[batch.len() - 1 - j];
        out[j] = extent(replacement.start, replacement.end, replacement.len);
        j += 1;
    }
}

/// The length of the base text, `base_len` bytes, once `batch` is applied:
/// what the ranges removed leave, plus what the replacements add. Saturating,
/// so total; exact for a validated batch whose result fits a `usize`.
pub fn result_len(base_len: usize, batch: &[Replacement]) -> usize {
    let mut removed: usize = 0;
    let mut added: usize = 0;
    let mut k = 0;
    while k < batch.len() {
        let replacement = batch[k];
        removed = removed.saturating_add(replacement.end.saturating_sub(replacement.start));
        added = added.saturating_add(replacement.len);
        k += 1;
    }
    base_len.saturating_sub(removed).saturating_add(added)
}

/// Copy `from[first..last]` into `out` from `at` on; returns where the next
/// byte goes. Stops at the end of `from` or of `out`.
fn copy(from: &[u8], first: usize, last: usize, out: &mut [u8], at: usize) -> usize {
    let mut i = first;
    let mut w = at;
    while i < last && i < from.len() && w < out.len() {
        out[w] = from[i];
        i += 1;
        w += 1;
    }
    w
}

/// Write into `out`, from its start, the text `base` becomes under the
/// replacements of `batch`, each range replaced at once: the untouched bytes
/// before each range, the replacement's text (the next `len` bytes of
/// `texts`), and after the last range the rest. For a validated batch that is
/// `result_len` bytes; `out` should be at least that long, and bytes past it
/// are left alone.
pub fn assemble(base: &[u8], batch: &[Replacement], texts: &[u8], out: &mut [u8]) {
    let mut at = 0;
    let mut t: usize = 0;
    let mut w = 0;
    let mut k = 0;
    while k < batch.len() {
        let replacement = batch[k];
        w = copy(base, at, replacement.start, out, w);
        let next = t.saturating_add(replacement.len);
        w = copy(texts, t, next, out, w);
        t = next;
        at = replacement.end;
        k += 1;
    }
    copy(base, at, base.len(), out, w);
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    fn replacement(start: usize, end: usize, text: &[u8]) -> (Replacement, &[u8]) {
        (
            Replacement {
                start,
                end,
                len: text.len(),
            },
            text,
        )
    }

    /// The batch and its texts, as `assemble` takes them.
    fn split(pairs: &[(Replacement, &[u8])]) -> (Vec<Replacement>, Vec<u8>) {
        (
            pairs.iter().map(|(r, _)| *r).collect(),
            pairs.iter().flat_map(|(_, t)| t.iter().copied()).collect(),
        )
    }

    fn assembled(base: &[u8], pairs: &[(Replacement, &[u8])]) -> Vec<u8> {
        let (batch, texts) = split(pairs);
        let mut out = vec![0; result_len(base.len(), &batch)];
        assemble(base, &batch, &texts, &mut out);
        out
    }

    #[test]
    fn every_range_is_replaced_at_once() {
        let base = b"0123456789";
        let batch = [
            replacement(0, 2, b"ab"),
            replacement(4, 4, b"XYZ"),
            replacement(6, 9, b""),
        ];
        assert_eq!(assembled(base, &batch), b"ab23XYZ459");
        assert_eq!(assembled(base, &[]), base);
    }

    #[test]
    fn the_journal_lists_the_batch_back_to_front() {
        let (batch, _) = split(&[replacement(0, 2, b"abc"), replacement(5, 8, b"")]);
        let mut out = [(0, 0, 0); 2];
        journal(&batch, &mut out);
        assert_eq!(out, [(5, 8, 5), (0, 2, 3)]);
        assert_eq!(extent(7, 9, 4), (7, 9, 11));
    }

    #[test]
    fn nothing_fails_at_the_edges() {
        let mut out = [0u8; 3];
        // an out of bounds range copies what exists and stops
        let (batch, texts) = split(&[replacement(5, 9, b"zz")]);
        assemble(b"ab", &batch, &texts, &mut out);
        assert_eq!(extent(usize::MAX, usize::MAX, 9).2, usize::MAX);
        assert_eq!(result_len(1, &split(&[replacement(0, 5, b"")]).0), 0);
        let mut short = [(0, 0, 0); 1];
        journal(
            &split(&[replacement(0, 1, b"a"), replacement(2, 3, b"b")]).0,
            &mut short,
        );
        assert_eq!(short, [(2, 3, 3)]);
    }
}
