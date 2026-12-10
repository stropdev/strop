//! Ropey against the kernel's byte semantics (#510, decision F8): random
//! validated batches go through `Buffer`, and its text and journal must be
//! what `strop_kernel::edit` (proved over its translation) gives, byte for
//! byte. Ropey is trusted; this is the check.
use super::Buffer;
use crate::{Range, Replacement};
use strop_kernel::edit;

/// A small deterministic generator (xorshift): no clock, no dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

const PIECES: [&str; 8] = ["a", "bc", "\n", "é", "ß\n", "日本", "", "x y"];

fn text(rng: &mut Rng, pieces: usize) -> String {
    (0..pieces)
        .map(|_| PIECES[rng.below(PIECES.len())])
        .collect()
}

/// The byte offsets of `base` a replacement may start or end at.
fn boundaries(base: &str) -> Vec<usize> {
    (0..=base.len())
        .filter(|&at| base.is_char_boundary(at))
        .collect()
}

/// A random batch that `prepare_replacements` accepts: strictly ascending
/// starts, each range ending by the next one's start.
fn batch(rng: &mut Rng, base: &str) -> Vec<Replacement> {
    let cuts = boundaries(base);
    let mut out = Vec::new();
    let mut floor = 0;
    for _ in 0..rng.below(6) {
        let starts: Vec<usize> = cuts.iter().copied().filter(|&c| c >= floor).collect();
        if starts.is_empty() {
            break;
        }
        let start = starts[rng.below(starts.len())];
        let ends: Vec<usize> = cuts.iter().copied().filter(|&c| c >= start).collect();
        // mostly short ranges, so a batch holds several
        let end = ends[rng.below(ends.len().min(4))];
        let pieces = rng.below(4);
        let inserted = text(rng, pieces);
        if start == end && inserted.is_empty() {
            continue;
        }
        out.push(Replacement::new(Range::charwise(start, end), inserted));
        // the next start must be strictly after this one
        floor = end.max(start + 1);
        while floor <= base.len() && !base.is_char_boundary(floor) {
            floor += 1;
        }
    }
    out
}

#[test]
fn ropey_applies_a_validated_batch_as_the_kernel_says() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for round in 0..2000 {
        let pieces = 1 + rng.below(12);
        let base = text(&mut rng, pieces);
        let replacements = batch(&mut rng, &base);
        let mut buffer = Buffer::from_text(&base);
        let revision = buffer.revision();
        let prepared = match buffer.prepare_replacements(revision, replacements.clone()) {
            Ok(prepared) => prepared,
            Err(error) => panic!("round {round}: {error} for {replacements:?} on {base:?}"),
        };
        buffer.clear_changes();
        buffer.apply_prepared(prepared, false).unwrap();

        let kernel: Vec<edit::Replacement> = replacements
            .iter()
            .map(|r| edit::Replacement {
                start: r.range.start.get(),
                end: r.range.end.get(),
                len: r.text.len(),
            })
            .collect();
        let texts: Vec<u8> = replacements.iter().flat_map(|r| r.text.bytes()).collect();
        let mut want = vec![0; edit::result_len(base.len(), &kernel)];
        edit::assemble(base.as_bytes(), &kernel, &texts, &mut want);
        assert_eq!(
            buffer.text().to_string().as_bytes(),
            &want[..],
            "round {round}: bytes of {replacements:?} on {base:?}"
        );

        let mut journal = vec![(0, 0, 0); kernel.len()];
        edit::journal(&kernel, &mut journal);
        let seen: Vec<_> = buffer
            .changes()
            .iter()
            .map(|change| change.extent())
            .collect();
        assert_eq!(seen, journal, "round {round}: journal of {replacements:?}");
    }
}

#[test]
fn a_replaced_range_is_the_only_text_that_changes() {
    // EDIT-7 on the real buffer: a byte outside every range is at the
    // position the journal maps it to, unchanged.
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for round in 0..500 {
        let pieces = 2 + rng.below(10);
        let base = text(&mut rng, pieces);
        let replacements = batch(&mut rng, &base);
        let mut buffer = Buffer::from_text(&base);
        let prepared = buffer
            .prepare_replacements(buffer.revision(), replacements.clone())
            .unwrap();
        buffer.clear_changes();
        buffer.apply_prepared(prepared, false).unwrap();
        let after = buffer.text().to_string();
        let journal: Vec<_> = buffer
            .changes()
            .iter()
            .map(|change| change.extent())
            .collect();
        for (p, byte) in base.bytes().enumerate() {
            let outside = replacements
                .iter()
                .all(|r| p < r.range.start.get() || r.range.end.get() <= p);
            if outside {
                let at = strop_kernel::editmap::map_through_edits(p, &journal);
                assert_eq!(
                    after.as_bytes()[at],
                    byte,
                    "round {round}: byte {p} of {base:?}"
                );
            }
        }
    }
}
