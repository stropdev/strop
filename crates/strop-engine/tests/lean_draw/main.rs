//! The drawing laws of `proofs/Draw` (#1200) against the shipped functions, in
//! two halves. `replay` runs every record of `draw-vectors.txt`, the Lean
//! models' answers on seeded random inputs (the proofs gate regenerates the
//! file and refuses drift), through the Rust the editor calls. `laws` checks
//! the proved statements directly on that Rust with fresh random inputs,
//! including the wide characters the models abstract into cell counts.

mod laws;
mod replay;
