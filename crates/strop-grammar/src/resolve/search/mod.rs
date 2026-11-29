//! Search entry points over the compiled query's regex (#320). The
//! iteration rules are written once, here: matches do not overlap, an
//! empty match advances one character, an empty match at the end of the
//! buffer is not reported by a walk, and `backward` is the last match of
//! the walk that starts before the cursor.

use std::ops::ControlFlow;

use memchr::memmem;
use regex_cursor::regex_automata::util::captures::Captures;
use regex_cursor::Input;
use strop_core::id::ByteOffset;
use strop_core::Buffer;

use crate::query::cursor::RopeCursor;
use crate::query::{CompiledQuery, QueryError, SearchMatch};

#[cfg(test)]
mod literal;
#[cfg(test)]
mod old;

fn hit(start: usize, end: usize) -> SearchMatch {
    SearchMatch {
        start: ByteOffset::new(start),
        end: ByteOffset::new(end),
    }
}

/// One query's searches over one buffer, sharing a capture buffer.
struct Walker<'a> {
    buf: &'a Buffer,
    query: &'a CompiledQuery,
    caps: Captures,
    /// Whether a search must resolve capture groups: for `\zs`/`\ze`, or
    /// because the caller reads the groups.
    captures: bool,
}

impl<'a> Walker<'a> {
    fn new(buf: &'a Buffer, query: &'a CompiledQuery, groups: bool) -> Result<Self, QueryError> {
        let lowered = &query.program().lowered;
        Ok(Self {
            buf,
            query,
            caps: lowered.regex.create_captures(),
            captures: groups
                || lowered.zs.is_some()
                || lowered.ze.is_some()
                || lowered.dollar.is_some(),
        })
    }

    /// The first match whose start is at or after `at` (a character
    /// boundary), as the reported span (`\zs`/`\ze` applied). The text
    /// before `at` is context for anchors and word boundaries.
    fn find(&mut self, at: usize) -> Result<Option<(usize, usize)>, QueryError> {
        if self.query.cancelled() {
            return Err(QueryError::Cancelled);
        }
        let lowered = &self.query.program().lowered;
        let len = self.buf.len_bytes();
        let cursor = RopeCursor::at(self.buf.text(), at, self.query.cancel_flag());
        let mut input = Input::new(cursor);
        input.set_span(at..len);
        let found = if self.captures {
            lowered.regex.search_captures(input, &mut self.caps);
            self.caps.get_match().map(|m| {
                let start = lowered.zs.and_then(|zs| self.caps.get_group(zs));
                let end = lowered
                    .ze
                    .and_then(|ze| self.caps.get_group(ze))
                    .or_else(|| self.dollar());
                (
                    start.map_or(m.start(), |zs| zs.start),
                    end.map_or(m.end(), |ze| ze.start),
                )
            })
        } else {
            lowered.regex.search(input).map(|m| (m.start(), m.end()))
        };
        // the cursor ends a cancelled search early: whatever it found is
        // not the answer
        if self.query.cancelled() {
            return Err(QueryError::Cancelled);
        }
        Ok(found)
    }

    /// Where a final `$` held, when it consumed a `\r\n` to check that
    /// one follows (the last match `find` resolved with captures).
    fn dollar(&self) -> Option<regex_cursor::regex_automata::Span> {
        let lowered = &self.query.program().lowered;
        lowered
            .dollar
            .and_then(|dollar| self.caps.get_group(dollar))
    }

    /// `groups[n - 1]` is `\n` of the last match `find` resolved with
    /// captures. Groups closing after a final `$` stop where it held.
    fn groups(&self, out: &mut Vec<Option<SearchMatch>>) -> Result<(), QueryError> {
        out.clear();
        let limit = self.dollar().map_or(usize::MAX, |span| span.start);
        for group in 1..=self.query.program().lowered.groups {
            out.push(
                self.caps
                    .get_group(group)
                    .map(|span| hit(span.start.min(limit), span.end.min(limit))),
            );
        }
        Ok(())
    }

    /// The next character boundary strictly after `pos`.
    fn next_boundary(&self, pos: usize) -> usize {
        let len = self.buf.len_bytes();
        if pos >= len {
            return len + 1;
        }
        let text = self.buf.text();
        let (chunk, chunk_start, _, _) = text.chunk_at_byte(pos);
        let lead = chunk.as_bytes()[pos - chunk_start];
        let width = match lead {
            0x00..=0x7f => 1,
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            _ => 4,
        };
        (pos + width).min(len)
    }
}

/// Occurrence selection's matcher (0049 §7): plain bytes, no pattern
/// syntax, never cancelled, so punctuation in the needle is just bytes.
/// Returns the first `[start, end)` at or after `from` (clamped up to a
/// char boundary).
pub fn literal_from(buf: &Buffer, from: usize, needle: &[u8]) -> Option<(usize, usize)> {
    let from = buf.ceil_boundary(from.min(buf.len_bytes()));
    if needle.is_empty() || from + needle.len() > buf.len_bytes() {
        return None;
    }
    let finder = memmem::Finder::new(needle);
    // a window of whole chunks, keeping the last `needle.len() - 1`
    // bytes so a match straddling two chunks is whole in the window
    let mut window: Vec<u8> = Vec::new();
    let (chunks, mut window_start, _, _) = buf.text().chunks_at_byte(from);
    let mut skip = from - window_start;
    for chunk in chunks {
        window.extend_from_slice(chunk.as_bytes());
        if let Some(at) = finder.find(&window[skip..]) {
            let start = window_start + skip + at;
            return Some((start, start + needle.len()));
        }
        let keep = (needle.len() - 1).min(window.len());
        let drop = window.len() - keep;
        window.drain(..drop);
        window_start += drop;
        skip = skip.saturating_sub(drop);
    }
    None
}

pub(crate) fn forward(
    buf: &Buffer,
    from: usize,
    query: &CompiledQuery,
) -> Result<Option<SearchMatch>, QueryError> {
    let from = buf.ceil_boundary(from.min(buf.len_bytes()));
    let mut walker = Walker::new(buf, query, false)?;
    Ok(walker.find(from)?.map(|(start, end)| hit(start, end)))
}

pub(crate) fn backward(
    buf: &Buffer,
    from: usize,
    query: &CompiledQuery,
) -> Result<Option<SearchMatch>, QueryError> {
    let from = from.min(buf.len_bytes());
    let mut found = None;
    visit_all(buf, query, |hit| {
        if hit.start.get() >= from {
            return ControlFlow::Break(());
        }
        found = Some(hit);
        ControlFlow::Continue(())
    })?;
    Ok(found)
}

pub(crate) fn all(buf: &Buffer, query: &CompiledQuery) -> Result<Vec<SearchMatch>, QueryError> {
    let mut hits = Vec::new();
    visit_all(buf, query, |hit| {
        hits.push(hit);
        ControlFlow::Continue(())
    })?;
    Ok(hits)
}

pub(crate) fn visit_all(
    buf: &Buffer,
    query: &CompiledQuery,
    mut visitor: impl FnMut(SearchMatch) -> ControlFlow<()>,
) -> Result<(), QueryError> {
    walk(buf, query, 0, false, |hit, _| visitor(hit))
}

/// Every match starting at or after `from` (a character boundary) with
/// its capture groups (`:s` replacements read `\1`). Text before `from`
/// is still context for anchors.
pub(crate) fn visit_captures(
    buf: &Buffer,
    query: &CompiledQuery,
    from: usize,
    visitor: impl FnMut(SearchMatch, &[Option<SearchMatch>]) -> ControlFlow<()>,
) -> Result<(), QueryError> {
    walk(buf, query, from, true, visitor)
}

fn walk(
    buf: &Buffer,
    query: &CompiledQuery,
    from: usize,
    groups: bool,
    mut visitor: impl FnMut(SearchMatch, &[Option<SearchMatch>]) -> ControlFlow<()>,
) -> Result<(), QueryError> {
    let mut walker = Walker::new(buf, query, groups)?;
    let len = buf.len_bytes();
    let mut spans = Vec::new();
    let mut at = from.min(len);
    while at <= len {
        let Some((start, end)) = walker.find(at)? else {
            break;
        };
        if start < len || start < end {
            if groups {
                walker.groups(&mut spans)?;
            }
            if visitor(hit(start, end), &spans).is_break() {
                return Ok(());
            }
        }
        at = if end > start {
            end
        } else {
            walker.next_boundary(start)
        };
    }
    Ok(())
}

#[cfg(test)]
mod differential;
#[cfg(test)]
mod tests;
