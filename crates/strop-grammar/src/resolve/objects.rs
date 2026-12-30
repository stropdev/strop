//! Text objects: bracket blocks, quotes, tags, paragraphs and the
//! surround table — nesting-aware, cursor-on-delimiter counts as inside
//! (vim). Each object answers with an `Extent` in Vim's own terms (a
//! start, an end position and how the end counts), so the range rules in
//! `resolve` read objects and motions the same way.

use strop_core::Buffer;

use super::walk::{Step, Walk};
use super::{blocks, tags, words, Kind, StructuralObject, StructuralOracle};
use crate::types::Object;

/// What a text object covers: `end` is a cursor position, read by `kind`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Extent {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) kind: Kind,
}

/// Resolve a text object at `cursor`. `selection` is a Visual selection
/// of more than one character, as `(anchor, head)`: word, paragraph and
/// bracket objects extend it, and a word object then answers in that
/// order (`start` is the anchor, `end` the new head).
pub(crate) fn extent(
    buf: &Buffer,
    cursor: usize,
    selection: Option<(usize, usize)>,
    object: Object,
    inner: bool,
    count: usize,
    oracle: Option<&dyn StructuralOracle>,
) -> Option<Extent> {
    let extending = selection.filter(|(anchor, head)| anchor != head);
    let structural = |kind| structural_extent(buf, cursor, kind, inner, count, oracle);
    match object {
        Object::Word | Object::BigWord => {
            let big = object == Object::BigWord;
            let word = words::object(buf, cursor, extending, count, !inner, big)?;
            Some(Extent {
                start: word.start,
                end: word.end,
                kind: if word.inclusive {
                    Kind::Inclusive
                } else {
                    Kind::Exclusive
                },
            })
        }
        Object::Paragraph => paragraph_extent(buf, cursor, extending, inner, count),
        Object::Quote(quote) => quote_extent(buf, cursor, quote, inner, count),
        Object::Bracket { open, close } => {
            block(buf, cursor, selection, count, !inner, open, close)
        }
        Object::Nearest => {
            let (open, close) = surround_pair(buf, cursor, 'm', count)?;
            Some(if inner {
                Extent {
                    start: buf.ceil_boundary(open + 1),
                    end: close,
                    kind: Kind::Exclusive,
                }
            } else {
                Extent {
                    start: open,
                    end: close,
                    kind: Kind::Inclusive,
                }
            })
        }
        Object::Tag => {
            let element = tags::element(buf, cursor, count)?;
            let (start, end) = if inner {
                (element.open.1, element.close.0)
            } else {
                (element.open.0, element.close.1)
            };
            Some(Extent {
                start,
                end,
                kind: Kind::Exclusive,
            })
        }
        Object::Function => structural(StructuralObject::Function),
        Object::Class => structural(StructuralObject::Class),
        Object::Argument => structural(StructuralObject::Argument),
        Object::Comment => structural(StructuralObject::Comment),
    }
}

/// `ip` / `ap`, extending a selection that spans lines.
fn paragraph_extent(
    buf: &Buffer,
    cursor: usize,
    extending: Option<(usize, usize)>,
    inner: bool,
    count: usize,
) -> Option<Extent> {
    let across_lines = extending.filter(|&(anchor, head)| buf.line_of(anchor) != buf.line_of(head));
    if let Some((anchor, head)) = across_lines {
        let line = blocks::paragraph_extend(buf, anchor, head, count, !inner)?;
        return Some(Extent {
            start: anchor,
            end: buf.line_start(line),
            kind: Kind::Linewise,
        });
    }
    let (first, last) = blocks::paragraph_object(buf, cursor, count, !inner)?;
    Some(Extent {
        start: buf.line_start(first),
        end: buf.line_start(last),
        kind: Kind::Linewise,
    })
}

/// `i"` / `a"`: `a` takes the blanks after the quote, or else before it.
fn quote_extent(
    buf: &Buffer,
    cursor: usize,
    quote: char,
    inner: bool,
    count: usize,
) -> Option<Extent> {
    let (open, close) = quote_pair(buf, cursor, quote)?;
    let line = buf.line_of(open);
    let blank = |at: usize| matches!(buf.byte(at), b' ' | b'\t');
    let (mut start, mut end) = (open, close + 1);
    if inner && count < 2 {
        (start, end) = (open + 1, close);
    } else if !inner {
        let line_end = buf.line_end(line);
        if end < line_end && blank(end) {
            while end < line_end && blank(end) {
                end = end.saturating_add(1);
            }
        } else {
            let line_start = buf.line_start(line);
            while start > line_start && blank(start - 1) {
                start = start.saturating_sub(1);
            }
        }
    }
    Some(Extent {
        start,
        end,
        kind: Kind::Exclusive,
    })
}

/// An object the syntax tree names, clamped to the buffer.
fn structural_extent(
    buf: &Buffer,
    cursor: usize,
    kind: StructuralObject,
    inner: bool,
    count: usize,
    oracle: Option<&dyn StructuralOracle>,
) -> Option<Extent> {
    let (start, end) = oracle?.object_range(kind, inner, cursor, count)?;
    let max = buf.len_bytes();
    let start = start.min(max);
    Some(Extent {
        start,
        end: end.min(max).max(start),
        kind: Kind::Exclusive,
    })
}

/// `i(` / `a(` and friends with a count (Vim's `current_block`): the
/// count-th enclosing pair. Inner leaves out the brackets, and — when
/// the closing bracket has only indent before it — that indent and the
/// line break, which is what makes `di{` take whole lines.
fn block(
    buf: &Buffer,
    cursor: usize,
    selection: Option<(usize, usize)>,
    count: usize,
    around: bool,
    open: char,
    close: char,
) -> Option<Extent> {
    let (open, close) = (open as u8, close as u8);
    let extending = selection.filter(|(anchor, head)| anchor != head);
    let (low, high) = extending.map_or((cursor, cursor), |(a, h)| (a.min(h), a.max(h)));
    let from = search_origin(buf, low, open, extending.is_some());
    let mut start = counted_open(buf, from, open, close, count)?;
    let mut end = blocks::unmatched(buf, start, open, close, true, 1)?;
    if around {
        return Some(Extent {
            start,
            end,
            kind: Kind::Inclusive,
        });
    }
    loop {
        let inside = Inside::of(buf, start, end);
        if selection.is_none() {
            return Some(inside.operated());
        }
        // A selection that already covers this block's inside grows to
        // the next block out.
        if !inside.covered_by(low, high) {
            return inside.selected();
        }
        let mut outer = Walk::new(buf, low);
        outer.decl();
        start = blocks::unmatched(buf, outer.pos, open, close, false, 1)?;
        end = blocks::unmatched(buf, start, open, close, true, 1)?;
    }
}

/// Where the search for the enclosing bracket starts: a fresh object
/// steps into a block that opens in the indent or under the cursor.
fn search_origin(buf: &Buffer, low: usize, open: u8, extending: bool) -> usize {
    let mut from = Walk::new(buf, low);
    if extending {
        return from.pos;
    }
    if open == b'{' {
        while from.in_indent(1) {
            if from.inc() != Step::Char {
                break;
            }
        }
    }
    if from.ch() == Some(char::from(open)) {
        from.inc();
    }
    from.pos
}

/// The opening bracket of the `count`-th block around `at`.
fn counted_open(buf: &Buffer, mut at: usize, open: u8, close: u8, count: usize) -> Option<usize> {
    // Not inside a block: the next one that opens after the cursor
    // (Vim searches forward for the opening bracket, skipping closers).
    let enclosed = blocks::unmatched(buf, at, open, close, false, 1).is_some();
    let mut start = None;
    for _ in 0..count {
        // fewer blocks than the count: Vim selects nothing
        at = if enclosed {
            blocks::unmatched(buf, at, open, close, false, 1)?
        } else {
            blocks::unmatched(buf, at, close, open, true, 1)?
        };
        start = Some(at);
    }
    start
}

/// The text between a block's brackets.
struct Inside<'a> {
    first: Walk<'a>,
    last: Walk<'a>,
    /// Only indent stands before the closing bracket.
    line_start: bool,
}

impl<'a> Inside<'a> {
    fn of(buf: &'a Buffer, start: usize, end: usize) -> Self {
        let mut first = Walk::new(buf, start);
        first.incl();
        let mut last = Walk::new(buf, end);
        let mut line_start = last.col() == 0;
        last.decl();
        while last.in_indent(1) {
            line_start = true;
            if last.decl() != Step::Char {
                break;
            }
        }
        Self {
            first,
            last,
            line_start,
        }
    }

    fn covered_by(&self, low: usize, high: usize) -> bool {
        self.first.pos >= low && self.last.pos <= high && self.first.pos != self.last.pos
    }

    /// What Visual mode selects.
    fn selected(mut self) -> Option<Extent> {
        if self.first.pos > self.last.pos {
            // nothing between the brackets: Visual selects nothing
            return None;
        }
        if self.line_start && !self.last.at_end() {
            self.last.inc();
        }
        Some(Extent {
            start: self.first.pos,
            end: self.last.pos,
            kind: Kind::Inclusive,
        })
    }

    /// What an operator takes.
    fn operated(mut self) -> Extent {
        let (end, kind) = if self.line_start {
            self.last.incl();
            (self.last.pos, Kind::Exclusive)
        } else if self.first.pos <= self.last.pos {
            (self.last.pos, Kind::Inclusive)
        } else {
            // nothing between the brackets
            (self.first.pos, Kind::Exclusive)
        };
        Extent {
            start: self.first.pos,
            end,
            kind,
        }
    }
}

/// % — matching pair. On a bracket: its mate. Else: first bracket on the
/// line right of cursor, then its mate (vim semantics).
pub(crate) fn match_pair(buf: &Buffer, pos: usize) -> Option<usize> {
    let end = buf.line_end(buf.line_of(pos));
    let from = (pos..end).find(|&at| super::pairs::delimiter_pair(buf.byte(at)).is_some())?;
    super::pairs::matching_delimiter_at(buf, from, || false)
        .ok()
        .flatten()
}

/// Find the enclosing bracket pair around `pos` (nesting-aware scan).
/// Cursor on either delimiter counts as inside the pair (vim semantics):
/// the backward scan starts just inside a close, the forward scan just
/// past the open.
pub(crate) fn bracket_pair(
    buf: &Buffer,
    pos: usize,
    open: char,
    close: char,
) -> Option<(usize, usize)> {
    // delimiters are ASCII by construction (the parser's alias map)
    let (Ok(open), Ok(close)) = (
        u8::try_from(u32::from(open)),
        u8::try_from(u32::from(close)),
    ) else {
        return None;
    };
    let n = buf.len_bytes();
    if n == 0 {
        return None;
    }
    let mut o = pos.min(n - 1);
    if buf.byte(o) == close && o > 0 {
        o -= 1;
    }
    // scan back for the unmatched open
    let mut depth = 0i32;
    loop {
        let b = buf.byte(o);
        if b == close {
            depth += 1;
        } else if b == open {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
        if o == 0 {
            return None;
        }
        o = o.saturating_sub(1);
    }
    let open_pos = o;
    // scan forward from just past the open for its close
    let mut depth = 0i32;
    let mut c = open_pos + 1;
    loop {
        if c >= n {
            return None;
        }
        let b = buf.byte(c);
        if b == open {
            depth += 1;
        } else if b == close {
            if depth == 0 {
                return Some((open_pos, c));
            }
            depth -= 1;
        }
        c = c.saturating_add(1);
    }
}

/// Quote pair on the current line. Vim's quote objects scan the whole
/// line: enclosing pair when inside or on a quote; the *next* pair when
/// the cursor sits before any quote on the line; nothing when past the
/// last pair.
pub(crate) fn quote_pair(buf: &Buffer, pos: usize, q: char) -> Option<(usize, usize)> {
    let q = u8::try_from(u32::from(q)).ok()?;
    let line = buf.line_of(pos);
    let start = buf.line_start(line);
    let end = buf.line_end(line);
    if pos < end && buf.byte(pos) == q {
        // On a quote it is not known whether it opens or closes a pair:
        // pair the quotes from the line's start, as Vim does, and take the
        // pair the cursor is in (a close quote escaped by a backslash does
        // not close).
        let next = |from: usize, escaped: bool| {
            (from..end).find(|&i| {
                buf.byte(i) == q
                    && !(escaped && i > start && buf.byte(i.saturating_sub(1)) == b'\\')
            })
        };
        let mut from = start;
        loop {
            let open = next(from, false).filter(|&open| open <= pos)?;
            let close = next(open.saturating_add(1), true)?;
            if pos <= close {
                return Some((open, close));
            }
            from = close.saturating_add(1);
        }
    }
    let open = (start..=pos.min(end)).rev().find(|&i| buf.byte(i) == q);
    let open = match open {
        Some(o) => o,
        None => (pos..end).find(|&i| buf.byte(i) == q)?, // forward-scan fallback
    };
    let close = (open + 1..end).find(|&i| buf.byte(i) == q)?;
    if pos > close {
        return None;
    }
    Some((open, close))
}

/// The `count`-th pair named by `key` around `pos`, as the positions of
/// its two delimiters: a pair of the surround table (`2md(` takes the
/// second parentheses out), or for `m` the `count`-th innermost pair of
/// any kind (kernel `selections::innermost`). Quotes do not nest.
pub(crate) fn surround_pair(
    buf: &Buffer,
    pos: usize,
    key: char,
    count: usize,
) -> Option<(usize, usize)> {
    if key == 'm' {
        return nearest_pair(buf, pos, count);
    }
    let (open, close) = crate::tables::pair(key)?;
    enclosing(buf, pos, open, close, count)
}

/// The `count`-th pair of one kind enclosing `pos`.
fn enclosing(
    buf: &Buffer,
    pos: usize,
    open: char,
    close: char,
    count: usize,
) -> Option<(usize, usize)> {
    if open == close {
        return if count <= 1 {
            quote_pair(buf, pos, open)
        } else {
            None
        };
    }
    let first = bracket_pair(buf, pos, open, close)?;
    if count <= 1 {
        return Some(first);
    }
    let (open, close) = (open as u8, close as u8);
    let start = blocks::unmatched(buf, first.0, open, close, false, count - 1)?;
    let end = blocks::unmatched(buf, start, open, close, true, 1)?;
    Some((start, end))
}

/// The `count`-th innermost pair of any kind holding the character at
/// `pos`: the innermost holding it, then each next one strictly around
/// the last.
fn nearest_pair(buf: &Buffer, pos: usize, count: usize) -> Option<(usize, usize)> {
    let mut ranges = Vec::new();
    for row in crate::tables::PAIRS {
        for level in 1..=count.max(1) {
            match enclosing(buf, pos, row.open, row.close, level) {
                Some((open, close)) => ranges.push((open, close + 1)),
                None => break,
            }
        }
    }
    let mut span = (pos, pos + 1);
    for step in 0..count.max(1) {
        let at = strop_kernel::selections::innermost(&ranges, span.0, span.1, step > 0)?;
        span = ranges[at];
    }
    Some((span.0, span.1 - 1))
}

#[cfg(test)]
mod tests;
