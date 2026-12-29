//! Ring-0 edit spine (`#510`, `docs/specs/edit.md` `EDIT-6`, `EDIT-7`, `EDIT-8`,
//! `docs/specs/history.md` `HIST-3`):
//!
//! - `step_geometry`: one replacement's journal extent `(start, old_end, new_end)`.
//! - `journal_batch`: the back-to-front application-order journal for a batch (`EDIT-8`).
//! - `splice`: single byte-slice replacement (`EDIT-6`, `EDIT-7`, `HIST-3` undo inverse).
//! - `apply_batch`: back-to-front batch application over bytes (`EDIT-6`, `EDIT-7`),
//!   matched against Ropey by `crates/strop-core/tests/edit_spine_differential.rs`.

use alloc::vec::Vec;

/// One applied replacement's journal extent `(start, old_end, new_end)`.
/// Called by `Buffer::replace_validated` (`strop-core`) and `journal_batch`.
pub fn step_geometry(start: usize, old_end: usize, repl_len: usize) -> (usize, usize, usize) {
    (start, old_end, start.saturating_add(repl_len))
}

/// Produce the application-order (back-to-front) journal entries
/// `(start, old_end, new_end)` for a batch of replacements (`EDIT-8`).
pub fn journal_batch(
    ranges: &[(usize, usize)],
    repl_lens: &[usize],
    out: &mut Vec<(usize, usize, usize)>,
) {
    let n = if ranges.len() < repl_lens.len() {
        ranges.len()
    } else {
        repl_lens.len()
    };
    if !crate::roomy(out.len(), n, 0) {
        return;
    }
    let mut k = n;
    while k > 0 {
        k -= 1;
        let range = ranges[k];
        let rlen = repl_lens[k];
        out.push(step_geometry(range.0, range.1, rlen));
    }
}

/// Append `text` with `start..end` replaced by `replacement` into `out`
/// (`EDIT-6`, `EDIT-7`, `HIST-3`). Clamps out-of-range/inverted indices so
/// the function is total on all inputs.
pub fn splice(text: &[u8], start: usize, end: usize, replacement: &[u8], out: &mut Vec<u8>) {
    if !crate::roomy(out.len(), text.len(), replacement.len()) {
        return;
    }
    let len = text.len();
    let s = if start <= len { start } else { len };
    let e_clamped = if end <= len { end } else { len };
    let e = if s <= e_clamped { e_clamped } else { s };

    let mut i = 0;
    while i < s {
        out.push(text[i]);
        i += 1;
    }
    let mut j = 0;
    while j < replacement.len() {
        out.push(replacement[j]);
        j += 1;
    }
    let mut t = e;
    while t < len {
        out.push(text[t]);
        t += 1;
    }
}

/// Sum the lengths of `spans[..n]` with saturating addition.
fn sum_span_lens(spans: &[(usize, usize)], n: usize) -> usize {
    let mut total: usize = 0;
    let mut i = 0;
    while i < n {
        total = total.saturating_add(spans[i].1);
        i += 1;
    }
    total
}

/// Copy `src` into `dst` (caller checked `roomy`).
fn copy_bytes(src: &[u8], dst: &mut Vec<u8>) {
    let mut i = 0;
    while i < src.len() {
        dst.push(src[i]);
        i += 1;
    }
}

/// Slice `payload[off..off+len]` clamped to `payload.len()`, and splice it into `cur` at `s..e`.
fn splice_payload_slice(
    cur: &[u8],
    start: usize,
    end: usize,
    payload: &[u8],
    span: (usize, usize),
    out: &mut Vec<u8>,
) {
    let p_start = if span.0 <= payload.len() {
        span.0
    } else {
        payload.len()
    };
    let p_end_raw = p_start.saturating_add(span.1);
    let p_end = if p_end_raw <= payload.len() {
        p_end_raw
    } else {
        payload.len()
    };
    splice(cur, start, end, &payload[p_start..p_end], out);
}

/// Apply a batch of replacements (`ranges[i]` in `text` replaced by
/// `payload[spans[i].0 .. spans[i].0 + spans[i].1]`) **back to front** and
/// append the resulting bytes to `out` (`EDIT-6`, `EDIT-7`).
pub fn apply_batch(
    text: &[u8],
    ranges: &[(usize, usize)],
    payload: &[u8],
    spans: &[(usize, usize)],
    out: &mut Vec<u8>,
) {
    let n = if ranges.len() < spans.len() {
        ranges.len()
    } else {
        spans.len()
    };
    let added = sum_span_lens(spans, n);
    let bound = usize::MAX >> 3;
    if out.len() >= bound || text.len() >= bound || added >= bound || text.len() + added >= bound {
        return;
    }
    let mut cur = Vec::new();
    copy_bytes(text, &mut cur);
    let mut k = n;
    while k > 0 {
        k -= 1;
        let range = ranges[k];
        let span = spans[k];
        let mut next = Vec::new();
        splice_payload_slice(&cur, range.0, range.1, payload, span, &mut next);
        cur = next;
    }
    copy_bytes(&cur, out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn splice_replaces_range_and_undo_restores_exact_bytes() {
        let base = b"hello world!";
        let mut after = Vec::new();
        splice(base, 6, 11, b"strop", &mut after);
        assert_eq!(after, b"hello strop!");

        let mut restored = Vec::new();
        splice(&after, 6, 11, &base[6..11], &mut restored);
        assert_eq!(restored, base);
    }

    #[test]
    fn apply_batch_back_to_front_matches_simultaneous_and_journal_tracks_bytes() {
        let base = b"aa bb cc dd";
        let ranges = [(0, 2), (6, 8)];
        let payload = b"XXXXY";
        let spans = [(0, 4), (4, 1)];
        let mut out = Vec::new();
        apply_batch(base, &ranges, payload, &spans, &mut out);
        assert_eq!(out, b"XXXX bb Y dd");

        let mut journal = Vec::new();
        journal_batch(&ranges, &[4, 1], &mut journal);
        assert_eq!(journal, vec![(6, 8, 7), (0, 2, 4)]);

        // Every byte outside all replaced ranges sits at map_through_edits(p, journal).
        for (p, &byte) in base.iter().enumerate() {
            let inside = ranges.iter().any(|&(s, e)| p >= s && p < e);
            if !inside {
                let mapped = crate::editmap::map_through_edits(p, &journal);
                assert_eq!(out[mapped], byte);
            }
        }
    }
}
