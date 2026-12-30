//! Paragraphs, sentences and unmatched brackets: `{` `}` `(` `)` `[(`
//! `[{` `])` `]}` and the `ip` / `ap` object — ports of Vim's `findpar`,
//! `findsent` and `current_par`.

use strop_core::Buffer;

use super::walk::{line_white, Step, Walk};

/// nroff macros that start a paragraph or section (Vim's default
/// 'paragraphs' and 'sections'), as two-character names.
const MACROS: &str = "IPLPPPQPP TPHPLIPpLpItpplpipbpSHNHH HUnhsh";

/// Vim's `startPS`: an empty line, a form feed, or an nroff macro line.
fn starts_paragraph(buf: &Buffer, line: usize) -> bool {
    let (start, end) = (buf.line_start(line), buf.line_end(line));
    if start == end {
        return true;
    }
    match buf.byte(start) {
        0x0c => true,
        b'.' => {
            let at = |offset: usize| buf.byte_at(start + offset).filter(|_| start + offset < end);
            let (first, second) = (at(1), at(2));
            MACROS.as_bytes().chunks(2).any(|pair| {
                let blank = |byte: Option<u8>| byte.is_none() || byte == Some(b' ');
                (first == Some(pair[0]) || (pair[0] == b' ' && blank(first)))
                    && (second == Some(pair[1])
                        || (pair[1] == b' ' && (blank(first) || blank(second))))
            })
        }
        _ => false,
    }
}

/// `{` / `}`: the target position and whether the motion became
/// inclusive (it does on the buffer's last line). `None` when the count
/// runs past the buffer's edge.
pub(crate) fn paragraph(
    buf: &Buffer,
    cursor: usize,
    forward: bool,
    count: usize,
) -> Option<(usize, bool)> {
    let last = buf.last_content_line();
    let mut line = buf.line_of(cursor).min(last);
    for remaining in (0..count).rev() {
        let mut skipped = false;
        let mut first = true;
        loop {
            if buf.line_start(line) != buf.line_end(line) {
                skipped = true;
            }
            if !first && skipped && starts_paragraph(buf, line) {
                break;
            }
            let edge = if forward { line == last } else { line == 0 };
            if edge {
                if remaining > 0 {
                    return None;
                }
                break;
            }
            line = if forward {
                line.saturating_add(1)
            } else {
                line.saturating_sub(1)
            };
            first = false;
        }
    }
    let (start, end) = (buf.line_start(line), buf.line_end(line));
    if forward && line == last && end > start {
        return Some((buf.clamp_boundary(end - 1).max(start), true));
    }
    Some((start, false))
}

const CLOSERS: &str = ")]\"'";
const ENDERS: &str = ".!?";

/// `(` / `)`: where the count-th sentence boundary is. `None` when the
/// count runs past the buffer's edge.
pub(crate) fn sentence(buf: &Buffer, cursor: usize, forward: bool, count: usize) -> Option<usize> {
    let mut pos = Walk::new(buf, cursor);
    for remaining in (0..count).rev() {
        if leave_boundary(&mut pos, forward)? == Departure::Search {
            back_over_trail(&mut pos, forward);
            if !seek_boundary(&mut pos, forward) {
                if remaining > 0 {
                    return None;
                }
                continue;
            }
        }
        while matches!(pos.ch(), Some(' ' | '\t')) {
            if pos.incl() == Step::Edge {
                break;
            }
        }
    }
    Some(pos.pos)
}

fn sentence_step(walk: &mut Walk, forward: bool) -> Step {
    if forward {
        walk.incl()
    } else {
        walk.decl()
    }
}

/// How one sentence motion got away from where it stood.
#[derive(PartialEq)]
enum Departure {
    /// Already on the next boundary's line.
    Arrived,
    /// The end of a sentence is still to be found.
    Search,
}

fn leave_boundary(pos: &mut Walk, forward: bool) -> Option<Departure> {
    if pos.at_end() {
        // On an empty line: skip to the next non-empty one.
        while sentence_step(pos, forward) != Step::Edge && pos.at_end() {}
        return Some(if forward {
            Departure::Arrived
        } else {
            Departure::Search
        });
    }
    if !forward {
        pos.decl();
    } else if pos.col() == 0 && starts_paragraph(pos.buf, pos.line()) {
        if pos.on_last_line() {
            return None;
        }
        pos.goto_line(pos.line() + 1);
        return Some(Departure::Arrived);
    }
    Some(Departure::Search)
}

/// Back to the previous character that is not blank or closing punctuation.
fn back_over_trail(pos: &mut Walk, forward: bool) {
    let trails = |c: char| c == ' ' || c == '\t' || ENDERS.contains(c) || CLOSERS.contains(c);
    let mut found_dot = false;
    while let Some(c) = pos.ch().filter(|&c| trails(c)) {
        let mut before = pos.clone();
        if before.decl() == Step::Edge || (before.on_empty_line() && forward) || found_dot {
            break;
        }
        found_dot = ENDERS.contains(c);
        if CLOSERS.contains(c)
            && !before
                .ch()
                .is_some_and(|b| ENDERS.contains(b) || CLOSERS.contains(b))
        {
            break;
        }
        pos.decl();
    }
}

/// On to the sentence's end or a paragraph's edge; false when the buffer
/// ran out first.
fn seek_boundary(pos: &mut Walk, forward: bool) -> bool {
    let start_line = pos.line();
    loop {
        let c = pos.ch();
        if c.is_none() || (pos.col() == 0 && starts_paragraph(pos.buf, pos.line())) {
            if !forward && pos.line() != start_line {
                pos.goto_line(pos.line() + 1);
            }
            return true;
        }
        if c.is_some_and(|c| ENDERS.contains(c)) {
            if let Some(after) = past_sentence_end(pos) {
                *pos = after;
                if pos.at_end() {
                    pos.inc();
                }
                return true;
            }
        }
        if sentence_step(pos, forward) == Step::Edge {
            return false;
        }
    }
}

/// Past the ender under the walk and its closers, when that ends a
/// sentence: a blank, a line's end or the buffer's edge follows.
fn past_sentence_end<'a>(pos: &Walk<'a>) -> Option<Walk<'a>> {
    let mut after = pos.clone();
    loop {
        if after.inc() == Step::Edge {
            return Some(after);
        }
        if !after.ch().is_some_and(|c| CLOSERS.contains(c)) {
            break;
        }
    }
    matches!(after.ch(), None | Some(' ' | '\t')).then_some(after)
}

/// `[(` `[{` (backward) and `])` `]}` (forward): the count-th unmatched
/// bracket of this kind, or the last one there is short of the count.
pub(crate) fn unmatched_upto(
    buf: &Buffer,
    cursor: usize,
    open: u8,
    close: u8,
    forward: bool,
    count: usize,
) -> Option<usize> {
    let mut found = None;
    let mut at = cursor;
    // Vim: from inside a double-quoted string, only brackets inside
    // that string match.
    let line = buf.line_of(cursor);
    let (line_start, line_end) = (buf.line_start(line), buf.line_end(line));
    let quotes: Vec<usize> = (line_start..line_end)
        .filter(|&i| buf.byte(i) == b'"' && (i == line_start || buf.byte(i - 1) != b'\\'))
        .collect();
    let before = quotes.iter().filter(|&&quote| quote < cursor).count();
    let within =
        (before % 2 == 1 && before < quotes.len()).then(|| (quotes[before - 1], quotes[before]));
    for _ in 0..count {
        match unmatched(buf, at, open, close, forward, 1).filter(|next| {
            // (brackets on other lines are not the string's concern)
            !(line_start..line_end).contains(next)
                || within.is_none_or(|(low, high)| low < *next && *next < high)
        }) {
            Some(next) => {
                at = next;
                found = Some(next);
            }
            None => break,
        }
    }
    found
}

/// The count-th unmatched bracket of this kind before (or, `forward`,
/// after) the cursor.
pub(crate) fn unmatched(
    buf: &Buffer,
    cursor: usize,
    open: u8,
    close: u8,
    forward: bool,
    count: usize,
) -> Option<usize> {
    let n = buf.len_bytes();
    let mut pos = cursor;
    for _ in 0..count {
        let mut depth = 0usize;
        loop {
            if forward {
                pos = pos.saturating_add(1);
                if pos >= n {
                    return None;
                }
            } else {
                if pos == 0 {
                    return None;
                }
                pos = pos.saturating_sub(1);
            }
            let byte = buf.byte(pos);
            let (same, other) = if forward {
                (close, open)
            } else {
                (open, close)
            };
            if byte == other {
                depth += 1;
            } else if byte == same {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
        }
    }
    Some(pos)
}

/// `ip` / `ap` outside Visual: the first and last line of the object.
pub(crate) fn paragraph_object(
    buf: &Buffer,
    cursor: usize,
    count: usize,
    around: bool,
) -> Option<(usize, usize)> {
    let last = buf.last_content_line();
    let white = |line: usize| line_white(buf, line);
    let from = buf.line_of(cursor).min(last);
    let white_in_front = white(from);
    let mut start = object_start(buf, from, white_in_front);
    // One past the white lines at the start, as Vim counts it.
    let mut end = start;
    while end <= last && white(end) {
        end = end.saturating_add(1);
    }
    let mut end = end as isize - 1;
    let mut remaining = count;
    if !around && white_in_front {
        remaining -= 1;
    }
    while remaining > 0 {
        remaining -= 1;
        if end == last as isize {
            return None;
        }
        let next = (end + 1) as usize;
        let do_white = !around && white(next);
        if around || !do_white {
            end = text_run_end(buf, (end + 1) as usize) as isize;
        }
        if remaining == 0 && white_in_front && around {
            break;
        }
        if around || do_white {
            end = white_run_end(buf, end as usize) as isize;
        }
    }
    let end = end.max(start as isize) as usize;
    if !white_in_front && !white(end) && around {
        while start > 0 && white(start - 1) {
            start = start.saturating_sub(1);
        }
    }
    Some((start, end))
}

/// The first line of the paragraph or white run `line` is in.
fn object_start(buf: &Buffer, mut line: usize, white_run: bool) -> usize {
    while line > 0 {
        let above_white = line_white(buf, line - 1);
        let boundary = if white_run {
            !above_white
        } else {
            above_white || starts_paragraph(buf, line)
        };
        if boundary {
            break;
        }
        line = line.saturating_sub(1);
    }
    line
}

/// The last line of the paragraph that goes on from `line`.
fn text_run_end(buf: &Buffer, mut line: usize) -> usize {
    while line < buf.last_content_line()
        && !line_white(buf, line + 1)
        && !starts_paragraph(buf, line + 1)
    {
        line = line.saturating_add(1);
    }
    line
}

/// The last white line that follows `line`, or `line`.
fn white_run_end(buf: &Buffer, mut line: usize) -> usize {
    while line < buf.last_content_line() && line_white(buf, line + 1) {
        line = line.saturating_add(1);
    }
    line
}

/// Which way a Visual `ip` / `ap` grows.
#[derive(Clone, Copy)]
struct Heading<'a> {
    buf: &'a Buffer,
    forward: bool,
}

impl Heading<'_> {
    fn at_edge(self, line: usize) -> bool {
        if self.forward {
            line == self.buf.last_content_line()
        } else {
            line == 0
        }
    }

    fn step(self, line: usize) -> usize {
        if self.forward {
            line.saturating_add(1)
        } else {
            line.saturating_sub(1)
        }
    }

    /// The far end of the white or text run `line` is in.
    fn run_end(self, mut line: usize, is_white: bool) -> usize {
        while !self.at_edge(line) {
            let next = self.step(line);
            let boundary = if self.forward { next } else { line };
            if is_white != line_white(self.buf, next)
                || (!is_white && starts_paragraph(self.buf, boundary))
            {
                break;
            }
            line = next;
        }
        line
    }

    /// Where one more object from `line` ends: one run for `ip`; for `ap`
    /// a second one of the other kind.
    fn object_end(self, mut line: usize, around: bool) -> usize {
        let mut previous: Option<bool> = None;
        for _ in 0..2 {
            line = self.step(line);
            let is_white = line_white(self.buf, line);
            if previous == Some(is_white) {
                return if self.forward { line - 1 } else { line + 1 };
            }
            line = self.run_end(line, is_white);
            if !around || self.at_edge(line) {
                break;
            }
            previous = Some(is_white);
        }
        line
    }
}

/// `ip` / `ap` extending a Visual selection whose head is on another
/// line than its anchor: the line the head moves to.
pub(crate) fn paragraph_extend(
    buf: &Buffer,
    anchor: usize,
    head: usize,
    count: usize,
    around: bool,
) -> Option<usize> {
    let from = buf.line_of(head).min(buf.last_content_line());
    let heading = Heading {
        buf,
        forward: from >= buf.line_of(anchor),
    };
    let mut line = from;
    for _ in 0..count {
        if heading.at_edge(line) {
            break;
        }
        line = heading.object_end(line, around);
    }
    (line != from).then_some(line)
}

#[cfg(test)]
mod tests;
