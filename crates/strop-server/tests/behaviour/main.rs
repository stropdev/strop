//! The engine behind the session: keys in, observation out (#488).
//!
//! Every test drives a `Session` the way a presentation does: requests in,
//! `turn()` and `wait()` to let accepted work land, and the engine's public
//! `Observation` out. Nothing here reads `Editor` internals, so the suite
//! keeps its meaning while the inside of `Editor` changes.
mod edit;
mod oracle;
mod search;
mod support;
