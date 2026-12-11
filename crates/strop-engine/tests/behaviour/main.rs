//! The engine behind its public facade: keys in, observation out.
//!
//! Everything here sees only `pub` items of `strop-engine`, so these tests keep
//! their meaning while `Editor`'s inside changes.
mod cmdline;
mod collections;
mod each_cursor;
mod edit;
mod ex;
mod hardening;
mod help;
mod indent;
mod input;
mod keybinds;
mod keymap;
mod keys;
mod mouse;
mod multicursor;
mod occurrence;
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
mod visual_object_ctrl_c;
