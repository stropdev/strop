//! The rope as `regex-cursor` reads it: chunk by chunk, with the work
//! owner's cancel flag read at every chunk the search moves forward to.
//! A cancelled search sees the text end early; the caller reads the flag
//! after the search and answers `QueryError::Cancelled`, so a cut-short
//! search never surfaces as a partial answer.

use std::sync::atomic::{AtomicBool, Ordering};

use regex_cursor::{Cursor, RopeyCursor};
use ropey::Rope;

pub(crate) struct RopeCursor<'a> {
    chunks: RopeyCursor<'a>,
    cancel: Option<&'a AtomicBool>,
}

impl<'a> RopeCursor<'a> {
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
