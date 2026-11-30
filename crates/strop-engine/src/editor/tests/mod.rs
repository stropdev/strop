//! Editing-behavior contract tests (0003 §5, 0006 tier 1): state
//! assertions drive the real Editor — no terminal, no timing.

pub use super::*;

mod alignment_tests;
mod decline_tests;
mod each_cursor_tests;
mod edit_tests;
mod fuzz_tests;
mod hardening_tests;
mod indent_tests;
mod keybinds_tests;
mod keys_tests;
mod ratchet_tests;
mod register_tests;
mod reviewer_battery;
mod scratch_tests;
mod search_tests;
mod smartindent_tests;
mod surround_many_tests;
mod surround_tests;
mod transaction_tests;
mod tree_indent_tests;
mod undo_tests;
mod visual_many_tests;
mod visual_object_tests;
