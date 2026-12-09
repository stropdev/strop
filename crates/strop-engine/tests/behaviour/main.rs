//! The engine behind its public facade: keys in, observation out.
//!
//! Everything here sees only `pub` items of `strop-engine`, so these tests keep
//! their meaning while `Editor`'s inside changes.
mod each_cursor;
mod edit;
mod hardening;
mod indent;
mod keybinds;
mod keys;
mod register;
mod reviewer_battery;
mod scratch;
mod search;
mod smartindent;
mod surround;
mod surround_many;
mod undo;
mod visual_many;
mod visual_object;
