//! strop ring-0 kernel (plans/0086): pure decisions over plain values.
//!
//! Everything here is plain safe Rust shaped for the Charon/Aeneas
//! translation: no IO, no floats, no `dyn`, no dependencies, `no_std` plus
//! `alloc`, no closures or iterator adaptors in proved code. The `proofs`
//! compose gate translates this crate to Lean 4 (`proofs/Extracted/`,
//! committed and drift-checked) and proves the theorems in `proofs/Kernel/`
//! over that translation. Proofs are about the shipped code: there is no
//! hand-written Lean copy of these functions.
#![deny(unreachable_pub)]
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod admission;
pub mod anchors;
pub mod boundary;
pub mod bridge;
pub mod cache;
pub mod coverage;
pub mod edit;
pub mod editmap;
pub mod excerpt;
pub mod generation;
pub mod grammar;
pub mod history;
pub mod intervals;
pub mod layout;
pub mod lines;
pub mod rank;
pub mod selections;
pub mod tickets;
pub mod viewport;

/// Whether a function that appends to a `Vec` may run: the vector holds
/// `out_len` items and the inputs `a` and `b`. No slice or `Vec` holds an
/// eighth of `usize::MAX` items (a larger one is larger than the address
/// space), so on every real input this is `true`. It exists so the proofs can
/// say these functions never fail: under it, no length sum or push can
/// overflow, and a refused call appends nothing.
pub(crate) fn roomy(out_len: usize, a: usize, b: usize) -> bool {
    let bound = usize::MAX >> 3;
    out_len < bound && a < bound && b < bound
}

#[cfg(test)]
mod tests {
    use super::roomy;

    #[test]
    fn the_guard_refuses_only_sizes_no_slice_can_have() {
        assert!(roomy(0, 0, 0));
        assert!(roomy(1 << 20, 1 << 20, 1 << 20));
        let bound = usize::MAX >> 3;
        assert!(roomy(bound - 1, bound - 1, bound - 1));
        assert!(!roomy(bound, 0, 0));
        assert!(!roomy(0, bound, 0));
        assert!(!roomy(0, 0, bound));
        assert!(!roomy(usize::MAX, usize::MAX, usize::MAX));
    }
}
