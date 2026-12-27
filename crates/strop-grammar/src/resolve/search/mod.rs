//! Search entry points over the compiled query's regex (#320). Project
//! atoms follow the picker's Rust regex iteration over individual lines.
//! Vim's iteration rules are written once, here: matches do not overlap, an
//! empty match advances one character, an empty match at the end of the
//! buffer is not reported by a walk, and `backward` is the last match of
//! the walk that starts before the cursor.

mod project;

use std::ops::ControlFlow;

use memchr::memmem;
use regex_cursor::regex_automata::util::captures::Captures;
use regex_cursor::Input;
use strop_core::id::ByteOffset;
use strop_core::Buffer;

use crate::query::cursor::RopeCursor;
use crate::query::{CompiledQuery, Program, QueryError, SearchMatch};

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
    prog: &'a Program,
    caps: Captures,
    /// Whether a search resolves capture groups: for the marker groups
    /// (`\zs`, `\ze`, a final `$`), or because the caller reads them.
    captures: bool,
}

impl<'a> Walker<'a> {
    fn new(buf: &'a Buffer, query: &'a CompiledQuery, groups: bool) -> Self {
        let prog = query.program();
        Self {
            buf,
            query,
            prog,
            caps: prog.regex.create_captures(),
            captures: groups || prog.zs.is_some() || prog.ze.is_some() || prog.dollar.is_some(),
        }
    }

    /// The first match whose start is at or after `at` (a character
    /// boundary), as the reported span (`\zs`/`\ze` applied). The text
    /// before `at` is context for anchors and word boundaries.
    fn find(&mut self, at: usize) -> Result<Option<(usize, usize)>, QueryError> {
        self.find_in(at, self.buf.len_bytes())
    }

    /// Bounded [`Self::find`]: restricts the search span to `at..limit`.
    fn find_in(&mut self, at: usize, limit: usize) -> Result<Option<(usize, usize)>, QueryError> {
        if self.query.cancelled() {
            return Err(QueryError::Cancelled);
        }
        let cursor = RopeCursor::at(self.buf.text(), at, self.query.cancel_flag());
        let mut input = Input::new(cursor);
        input.set_span(at..limit.min(self.buf.len_bytes()));
        let found = if self.captures {
            self.prog.regex.search_captures(input, &mut self.caps);
            self.caps.get_match().map(|m| {
                let start = self.marker(self.prog.zs);
                let end = self.marker(self.prog.ze).or(self.marker(self.prog.dollar));
                // `\ze` before `\zs` leaves an empty span at the start (vim)
                let start = start.unwrap_or(m.start());
                (start, end.unwrap_or(m.end()).max(start))
            })
        } else {
            self.prog.regex.search(input).map(|m| (m.start(), m.end()))
        };
        // the cursor ends a cancelled search early: whatever it found is
        // not the answer
        if self.query.cancelled() {
            return Err(QueryError::Cancelled);
        }
        Ok(found)
    }

    /// Where a marker group held in the last match `find` resolved with
    /// captures.
    fn marker(&self, group: Option<usize>) -> Option<usize> {
        group
            .and_then(|group| self.caps.get_group(group))
            .map(|span| span.start)
    }

    /// `groups[n - 1]` is `\n` of the last match `find` resolved with
    /// captures. A group closing after a final `$` stops where it held
    /// (the `\r\n` after it was only looked at).
    fn groups(&self, out: &mut Vec<Option<SearchMatch>>) {
        out.clear();
        let limit = self.marker(self.prog.dollar).unwrap_or(usize::MAX);
        for group in 1..=self.prog.groups {
            out.push(
                self.caps
                    .get_group(group)
                    .map(|span| hit(span.start.min(limit), span.end.min(limit))),
            );
        }
    }

    /// The next character boundary strictly after `pos`.
    fn next_boundary(&self, pos: usize) -> usize {
        next_boundary(self.buf, pos)
    }
}

/// The next character boundary strictly after `pos` (or `len + 1` past EOF).
pub(super) fn next_boundary(buf: &Buffer, pos: usize) -> usize {
    let len = buf.len_bytes();
    if pos >= len {
        return len.saturating_add(1);
    }
    let (chunk, chunk_start, _, _) = buf.text().chunk_at_byte(pos);
    let width = match chunk.as_bytes()[pos.saturating_sub(chunk_start)] {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    };
    pos.saturating_add(width).min(len)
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
    if query.is_project() {
        let mut first = None;
        project::walk(buf, query, from, false, |hit, _| {
            first = Some(hit);
            ControlFlow::Break(())
        })?;
        return Ok(first);
    }
    let from = buf.ceil_boundary(from.min(buf.len_bytes()));
    let len = buf.len_bytes();
    let mut walker = Walker::new(buf, query, false);
    // Vim scans the line from its start, a match at a time, and takes the
    // first that starts at or after the cursor: a match overlapping an
    // earlier one is never seen (`cpo` has `c`), and the scan goes no
    // further than the start of the next line.
    let line = buf.line_of(from);
    let next_line =
        (line.saturating_add(1) < buf.len_lines()).then(|| buf.line_start(line.saturating_add(1)));
    // after a final line break there is no line of its own to match on
    let phantom_end = len > 0 && buf.byte_at(len.saturating_sub(1)) == Some(b'\n');
    let mut at = buf.line_start(line);
    // every round moves `at` on by at least a byte, so this bound is never reached
    for _ in 0..len.saturating_add(2) {
        let Some((start, end)) = walker.find(at)? else {
            return Ok(None);
        };
        if start >= from {
            let on_the_phantom_line = start == len && end == len && phantom_end;
            return Ok((!on_the_phantom_line).then(|| hit(start, end)));
        }
        at = if end > start {
            end
        } else {
            walker.next_boundary(start)
        };
        match next_line {
            Some(limit) => at = at.min(limit),
            // on the last line only its end is left, and no match begins there
            None if at >= len => return Ok(None),
            None => {}
        }
    }
    Ok(None)
}

pub(crate) fn backward(
    buf: &Buffer,
    from: usize,
    query: &CompiledQuery,
) -> Result<Option<SearchMatch>, QueryError> {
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

/// Bounded [`visit_captures`]: visits matches whose start is in `from..stop_at`
/// and returns the next byte offset to resume from.
pub(crate) fn visit_captures_until(
    buf: &Buffer,
    query: &CompiledQuery,
    from: usize,
    stop_at: usize,
    visitor: impl FnMut(SearchMatch, &[Option<SearchMatch>]) -> ControlFlow<()>,
) -> Result<usize, QueryError> {
    walk_until(buf, query, from, stop_at, true, visitor)
}

fn walk(
    buf: &Buffer,
    query: &CompiledQuery,
    from: usize,
    groups: bool,
    visitor: impl FnMut(SearchMatch, &[Option<SearchMatch>]) -> ControlFlow<()>,
) -> Result<(), QueryError> {
    walk_until(buf, query, from, buf.len_bytes(), groups, visitor).map(|_| ())
}

fn walk_until(
    buf: &Buffer,
    query: &CompiledQuery,
    from: usize,
    stop_at: usize,
    groups: bool,
    mut visitor: impl FnMut(SearchMatch, &[Option<SearchMatch>]) -> ControlFlow<()>,
) -> Result<usize, QueryError> {
    if query.is_project() {
        return project::walk_until(buf, query, from, stop_at, groups, visitor);
    }
    let len = buf.len_bytes();
    let stop_at = stop_at.min(len);
    if from > len || (stop_at < len && from >= stop_at) {
        crate::resolve::check_cancel(query.cancel_flag())?;
        return Ok(from);
    }
    let mut walker = Walker::new(buf, query, groups);
    let span_end = if query.program().multiline {
        len
    } else {
        stop_at
    };
    let mut spans = Vec::new();
    let mut at = from;
    // every round moves `at` on by at least a byte, so this bound is never reached
    for _ in 0..len.saturating_add(2) {
        if at > len || (stop_at < len && at >= stop_at) {
            break;
        }
        let Some((start, end)) = walker.find_in(at, span_end)? else {
            break;
        };
        if stop_at < len && start >= stop_at {
            break;
        }
        let next_at = if end > start {
            end
        } else {
            walker.next_boundary(start)
        };
        if start < len || start < end {
            if groups {
                walker.groups(&mut spans);
            }
            if visitor(hit(start, end), &spans).is_break() {
                return Ok(next_at);
            }
        }
        at = next_at;
    }
    if stop_at < len {
        Ok(at.max(stop_at))
    } else {
        Ok(len.saturating_add(1))
    }
}

#[cfg(test)]
mod tests;
