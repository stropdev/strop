//! The shipped binary and the tested one have the same arithmetic (#474): an underflow traps
//! in a release build too (`overflow-checks = true` in `[profile.release]`), so
//! `cargo test --release` fails here if that setting is lost.
use std::hint::black_box;

#[test]
#[should_panic(expected = "overflow")]
fn a_usize_underflow_traps_in_every_profile() {
    let (low, high) = (black_box(1usize), black_box(2usize));
    black_box(low - high);
}
