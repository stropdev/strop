//! Differential property test comparing Ropey (`Buffer::apply_replacements`)
//! against the Ring-0 proved byte oracle (`strop_kernel::edit::{apply_batch,
//! journal_batch, splice}`, `#510`, Decision F8, `EDIT-6`, `EDIT-7`, `EDIT-8`, `HIST-3`).

use strop_core::{Buffer, Range, Replacement};

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next_u64() as usize) % upper
        }
    }
}

/// Decision F8 (#510): Ropey is trusted and checked against the proved
/// `strop_kernel::edit` byte oracle over 250 random multi-replacement batches
/// (including multi-byte UTF-8, pure inserts, pure deletes, adjacent edits,
/// and undo round-trips).
#[test]
fn ropey_matches_proved_kernel_edit_spine_on_random_batches() {
    let alphabet = ["a", "b", "\n", "é", "日", "🦀", " "];
    let mut rng = Rng(0x510_FEED_CAFE_BEEF);

    for round in 0..250usize {
        let base_len = rng.range(40);
        let mut base = String::new();
        for _ in 0..base_len {
            base.push_str(alphabet[rng.range(alphabet.len())]);
        }
        let boundaries: Vec<usize> = base
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(base.len()))
            .collect();

        // Build strictly ascending, non-overlapping replacements on UTF-8 boundaries.
        let mut ranges = Vec::new();
        let mut payload = Vec::new();
        let mut spans = Vec::new();
        let mut repl_lens = Vec::new();
        let mut replacements = Vec::new();

        let mut cursor = 0usize;
        let max_edits = rng.range(6) + 1;
        for _ in 0..max_edits {
            if cursor >= boundaries.len() {
                break;
            }
            let start_idx = cursor + rng.range(boundaries.len() - cursor);
            let end_idx = start_idx + rng.range(boundaries.len() - start_idx);
            let s = boundaries[start_idx];
            let e = boundaries[end_idx];

            let rep_chars = rng.range(4);
            let mut rep = String::new();
            for _ in 0..rep_chars {
                rep.push_str(alphabet[rng.range(alphabet.len())]);
            }
            if s == e && rep.is_empty() {
                cursor = end_idx + 1;
                continue;
            }
            let off = payload.len();
            payload.extend_from_slice(rep.as_bytes());
            ranges.push((s, e));
            spans.push((off, rep.len()));
            repl_lens.push(rep.len());
            replacements.push(Replacement::new(Range::charwise(s, e), rep));
            cursor = end_idx + 1;
        }

        // 1. Run proved kernel byte oracle + journal.
        let mut kernel_out = Vec::new();
        strop_kernel::edit::apply_batch(
            base.as_bytes(),
            &ranges,
            &payload,
            &spans,
            &mut kernel_out,
        );
        let mut kernel_journal = Vec::new();
        strop_kernel::edit::journal_batch(&ranges, &repl_lens, &mut kernel_journal);

        // 2. Run production Ropey `Buffer::apply_replacements`.
        let mut buf = Buffer::from_text(&base);
        let rev = buf.revision();
        buf.apply_replacements(rev, replacements, false)
            .expect("valid batch admitted");
        let rope_changes: Vec<(usize, usize, usize)> =
            buf.take_changes().into_iter().map(|c| c.extent()).collect();

        // EDIT-6: exact byte equality between Ropey and kernel back-to-front apply.
        assert_eq!(
            buf.text().to_string().as_bytes(),
            kernel_out.as_slice(),
            "round {round}: Ropey text diverged from proved kernel apply_batch"
        );
        // EDIT-8: exact journal entry equality in application order.
        assert_eq!(
            rope_changes, kernel_journal,
            "round {round}: Ropey journal diverged from proved kernel journal_batch"
        );
        // EDIT-7: every byte outside all replaced ranges sits at map_through_edits(p).
        for (p, &b) in base.as_bytes().iter().enumerate() {
            if !ranges.iter().any(|&(s, e)| p >= s && p < e) {
                let mapped = strop_kernel::editmap::map_through_edits(p, &kernel_journal);
                assert_eq!(
                    kernel_out[mapped], b,
                    "round {round}: byte at {p} moved to {mapped} changed"
                );
            }
        }
        // HIST-3: undo restores exact base bytes.
        if !ranges.is_empty() {
            buf.undo().expect("undo succeeds");
            assert_eq!(
                buf.text().to_string(),
                base,
                "round {round}: undo did not restore exact base text"
            );
        }
    }
}
