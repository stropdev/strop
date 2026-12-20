//! The one place strop rewrites the text of a `ropey::Rope` (EDIT-1,
//! `docs/specs/edit.md`).
//!
//! `[[workspace.metadata.tauten.ban]]` bans `Rope::insert` and `Rope::remove`
//! in the core tier, so a core crate edits a rope only through these two
//! functions. `.github/scripts/edit-gate.py` allows exactly two callers:
//! `Buffer::replace_validated`, which rewrites a document's rope, and the
//! history validation, which rewrites a scratch rope off to the side.

#![no_std]

use core::ops::Range;
use ropey::Rope;

/// Remove the characters in `range` from `rope`.
pub fn remove(rope: &mut Rope, range: Range<usize>) {
    rope.remove(range);
}

/// Insert `text` before character `at`.
pub fn insert(rope: &mut Rope, at: usize, text: &str) {
    rope.insert(at, text);
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::string::ToString;

    #[test]
    fn insert_and_remove_rewrite_by_character() {
        let mut rope = Rope::from_str("a\u{e9}c");
        insert(&mut rope, 1, "XY");
        assert_eq!(rope.to_string(), "aXY\u{e9}c");
        remove(&mut rope, 1..4);
        assert_eq!(rope.to_string(), "ac");
    }
}
