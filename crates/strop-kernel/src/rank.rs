//! Ranking order (measured-performance RFC, 0.79 amendment): the order a
//! picker lists its ranked rows in, and the merge of two runs already in
//! that order. `strop-picker`'s `rank` sorts by `before`; ranking a catalog
//! in chunks on several threads merges the chunks with `merge`.
//!
//! Proved (proofs/Kernel/Rank.lean):
//!
//! - `before` is higher score first, then the shorter row, then catalog
//!   order; on rows with distinct catalog positions it is a strict total
//!   order;
//! - `merge` appends the stable merge of its runs: a permutation of both,
//!   in `before` order when they are;
//! - merging the ordered chunks of a catalog, in any split, lists exactly
//!   what ordering the whole catalog at once lists.

/// A ranked row's order key (`length` is 0 for lists that do not break
/// ties on it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Key {
    pub score: u32,
    pub length: u32,
    pub item: u32,
}

/// Whether `a` is listed before `b`: higher score, then shorter, then
/// catalog order.
pub fn before(a: Key, b: Key) -> bool {
    if a.score != b.score {
        return a.score > b.score;
    }
    if a.length != b.length {
        return a.length < b.length;
    }
    a.item < b.item
}

/// Append the merge of two runs, each already in `before` order; on a tie
/// the row of `a` comes first.
pub fn merge(a: &[Key], b: &[Key], out: &mut alloc::vec::Vec<Key>) {
    if !crate::roomy(out.len(), a.len(), b.len()) {
        return;
    }
    let mut i = 0;
    let mut j = 0;
    while i < a.len() && j < b.len() {
        if before(b[j], a[i]) {
            out.push(b[j]);
            j += 1;
        } else {
            out.push(a[i]);
            i += 1;
        }
    }
    while i < a.len() {
        out.push(a[i]);
        i += 1;
    }
    while j < b.len() {
        out.push(b[j]);
        j += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    fn key(score: u32, length: u32, item: u32) -> Key {
        Key {
            score,
            length,
            item,
        }
    }

    #[test]
    fn higher_score_then_shorter_then_catalog_order() {
        assert!(before(key(9, 50, 7), key(3, 1, 0)));
        assert!(before(key(3, 1, 7), key(3, 2, 0)));
        assert!(before(key(3, 2, 0), key(3, 2, 7)));
        assert!(!before(key(3, 2, 7), key(3, 2, 7)));
    }

    #[test]
    fn merging_ordered_runs_orders_both() {
        let a = [key(9, 0, 1), key(5, 3, 4), key(5, 3, 6), key(1, 0, 0)];
        let b = [key(7, 0, 2), key(5, 2, 9), key(5, 3, 5)];
        let mut out = Vec::new();
        merge(&a, &b, &mut out);
        let mut sorted: Vec<Key> = a.iter().chain(b.iter()).copied().collect();
        sorted.sort_by(|x, y| {
            y.score
                .cmp(&x.score)
                .then(x.length.cmp(&y.length))
                .then(x.item.cmp(&y.item))
        });
        assert_eq!(out, sorted);
    }

    #[test]
    fn the_tail_of_either_run_follows_the_other_when_it_runs_out() {
        let a = [key(9, 0, 1), key(8, 0, 2)];
        let b = [key(7, 0, 3), key(6, 0, 4), key(5, 0, 5)];
        let mut out = Vec::new();
        merge(&a, &b, &mut out);
        assert_eq!(out, [a[0], a[1], b[0], b[1], b[2]]);
        out.clear();
        merge(&b, &a, &mut out);
        assert_eq!(out, [a[0], a[1], b[0], b[1], b[2]]);
        out.clear();
        merge(&a, &[], &mut out);
        merge(&[], &b, &mut out);
        assert_eq!(out, [a[0], a[1], b[0], b[1], b[2]]);
    }
}
