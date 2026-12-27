//! The rope as `regex-cursor` reads it: chunk by chunk, with the work
//! owner's cancel flag read at every chunk the search moves forward to.
//! A cancelled search sees the text end early; the caller reads the flag
//! after the search and answers `QueryError::Cancelled`, so a cut-short
//! search never surfaces as a partial answer.

use std::sync::atomic::{AtomicBool, Ordering};

use regex_cursor::{Cursor, RopeyCursor};
use ropey::{Rope, RopeSlice};

pub(crate) struct RopeCursor<'a> {
    chunks: RopeyCursor<'a>,
    cancel: Option<&'a AtomicBool>,
}

impl<'a> RopeCursor<'a> {
    /// A fresh haystack, with no look-around beyond this line's edges.
    pub(crate) fn line(line: RopeSlice<'a>, cancel: Option<&'a AtomicBool>) -> Self {
        Self {
            chunks: RopeyCursor::new(line),
            cancel,
        }
    }

    /// A cursor on the chunk holding byte `at`.
    pub(crate) fn at(rope: &'a Rope, at: usize, cancel: Option<&'a AtomicBool>) -> Self {
        Self {
            chunks: RopeyCursor::at(rope.slice(..), at),
            cancel,
        }
    }
}

impl Cursor for RopeCursor<'_> {
    fn chunk(&self) -> &[u8] {
        self.chunks.chunk()
    }

    fn utf8_aware(&self) -> bool {
        // ropey never splits a character across chunks
        true
    }

    fn advance(&mut self) -> bool {
        if self
            .cancel
            .is_some_and(|cancel| cancel.load(Ordering::Acquire))
        {
            return false;
        }
        self.chunks.advance()
    }

    fn backtrack(&mut self) -> bool {
        // never refused: the engine may only step back over text it has
        // already been given, and it treats a refusal as a broken cursor
        self.chunks.backtrack()
    }

    fn total_bytes(&self) -> Option<usize> {
        self.chunks.total_bytes()
    }

    fn offset(&self) -> usize {
        self.chunks.offset()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn long_rope() -> Rope {
        Rope::from_str(&"line of text\n".repeat(2000))
    }

    #[test]
    fn the_cursor_walks_chunks_forward_and_back() {
        let rope = long_rope();
        let mut cursor = RopeCursor::at(&rope, 0, None);
        assert!(cursor.utf8_aware());
        assert_eq!(cursor.total_bytes(), Some(rope.len_bytes()));
        assert_eq!(cursor.offset(), 0);
        assert!(!cursor.backtrack(), "nothing before the first chunk");
        let first = cursor.chunk().len();
        assert!(cursor.advance());
        assert_eq!(cursor.offset(), first);
        assert!(cursor.backtrack());
        assert_eq!(cursor.offset(), 0);
        let mut end = RopeCursor::at(&rope, rope.len_bytes(), None);
        assert!(!end.advance(), "nothing past the last chunk");
    }

    #[test]
    fn a_cancelled_cursor_sees_the_text_end_early() {
        let rope = long_rope();
        let cancel = AtomicBool::new(false);
        let mut cursor = RopeCursor::at(&rope, 0, Some(&cancel));
        assert!(cursor.advance());
        cancel.store(true, Ordering::Release);
        assert!(!cursor.advance());
    }
}
