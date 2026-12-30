//! Where each motion goes and how an operator reads it (exclusive,
//! inclusive, linewise) — one arm per motion, each following the Vim
//! command it implements (`nv_*` in normal.c).

use std::sync::atomic::AtomicBool;
use strop_core::Buffer;

use super::walk::Walk;
use super::{blocks, check_cancel, find_character, match_pair, words, Kind, StructuralOracle};
use crate::query::{search_backward, search_forward, CompiledQuery, QueryError, SearchMatch};
use crate::types::{Motion, Op};

mod screen;

/// A motion's destination.
pub(crate) struct Moved {
    pub(crate) to: usize,
    pub(crate) kind: Kind,
}

fn exclusive(to: usize) -> Option<Moved> {
    Some(Moved {
        to,
        kind: Kind::Exclusive,
    })
}
fn inclusive(to: usize) -> Option<Moved> {
    Some(Moved {
        to,
        kind: Kind::Inclusive,
    })
}
fn linewise(to: usize) -> Option<Moved> {
    Some(Moved {
        to,
        kind: Kind::Linewise,
    })
}

/// The first non-blank of `line` (its end when it has none).
pub(crate) fn first_non_blank(buf: &Buffer, line: usize) -> usize {
    let (start, end) = (buf.line_start(line), buf.line_end(line));
    (start..end)
        .find(|&at| !matches!(buf.byte(at), b' ' | b'\t'))
        .unwrap_or(end)
}

/// Where a whole-line command (`dd`, `_`) leaves the cursor in `line`:
/// yank, delete and the shifts keep the column (Neovim's
/// `nostartofline`), every other operator goes to the first non-blank.
pub(crate) fn line_landing(buf: &Buffer, cursor: usize, line: usize, op: Option<Op>) -> usize {
    match op {
        Some(Op::Yank | Op::Delete | Op::Indent | Op::Dedent) => same_column(buf, cursor, line),
        _ => first_non_blank(buf, line),
    }
}

/// The same byte column on another line, clamped to its text.
fn same_column(buf: &Buffer, cursor: usize, line: usize) -> usize {
    let (start, end) = (buf.line_start(line), buf.line_end(line));
    let last = buf.clamp_boundary(end.saturating_sub(1)).max(start);
    buf.clamp_boundary((start + buf.col_of(cursor)).min(last))
}

/// The cell the cursor shows on: a tab's last cell, any other character's
/// first (Vim's `w_virtcol`).
fn shown_cell(buf: &Buffer, cursor: usize, tab_width: usize) -> strop_core::id::DisplayColumn {
    if buf.byte_at(cursor) == Some(b'\t') {
        buf.cell_col_with_tab(cursor.saturating_add(1), tab_width)
            .saturating_sub(1)
    } else {
        buf.cell_col_with_tab(cursor, tab_width)
    }
}

/// The character of `line` at the display column the cursor wants
/// (`column`, else the one it shows), clamped to the line's text: Vim's
/// `coladvance` for `j` and `k`.
fn display_column(
    buf: &Buffer,
    cursor: usize,
    line: usize,
    column: Option<strop_core::id::DisplayColumn>,
    layout: &crate::ScreenLayout,
) -> usize {
    let wanted = column.unwrap_or_else(|| shown_cell(buf, cursor, layout.tab_width));
    buf.byte_at_cell(line, wanted, layout.tab_width, layout.allow_eol)
}

/// `count` lines down or up. `None` when not even one line can be moved
/// (Vim's `cursor_down` / `cursor_up` FAIL); a larger count clamps.
fn line_step(buf: &Buffer, cursor: usize, down: bool, count: usize) -> Option<usize> {
    let line = buf.line_of(cursor).min(buf.last_content_line());
    if count == 0 {
        return Some(line);
    }
    if down {
        (line < buf.last_content_line())
            .then(|| line.saturating_add(count).min(buf.last_content_line()))
    } else {
        (line > 0).then(|| line.saturating_sub(count))
    }
}

/// Vim's `adjust_cursor`: under an operator, a motion that stopped on a
/// non-empty line's end steps back onto its last character and becomes
/// inclusive. With no operator the position stands: Normal clamps the
/// cursor itself, and Visual lets it rest on the line's end.
fn off_line_end(walk: &mut Walk, kind: Kind, pending: bool) -> Kind {
    if pending && walk.col() > 0 && walk.at_end() {
        walk.dec();
        return Kind::Inclusive;
    }
    kind
}

/// What a motion starts from: the text, the cursor, how often, and the
/// operator waiting for it.
#[derive(Clone, Copy)]
struct Start<'a> {
    buf: &'a Buffer,
    cursor: usize,
    count: usize,
    op: Option<Op>,
}

impl Start<'_> {
    fn pending(self) -> bool {
        self.op.is_some()
    }

    fn line(self) -> usize {
        self.buf
            .line_of(self.cursor)
            .min(self.buf.last_content_line())
    }

    /// The line's last character: a base with its composing marks is one
    /// (on an empty line the step back is bounded by the line's start).
    fn last_char(self) -> usize {
        let line = self.line();
        let mut walk = Walk::new(self.buf, self.buf.line_end(line));
        walk.dec();
        walk.pos.max(self.buf.line_start(line))
    }
}

/// Resolve one motion from `cursor`. `Ok(None)` is Vim's failed motion:
/// nothing moves and a pending operator is cancelled.
pub(crate) fn moved(
    buf: &Buffer,
    cursor: usize,
    motion: &Motion,
    typed_count: Option<usize>,
    op: Option<Op>,
    cancel: Option<&AtomicBool>,
    oracle: Option<&dyn StructuralOracle>,
) -> Result<Option<Moved>, QueryError> {
    let count = typed_count.unwrap_or(1);
    let at = Start {
        buf,
        cursor,
        count,
        op,
    };
    Ok(match motion {
        Motion::Left => left(at),
        Motion::Right => right(at),
        Motion::Down { column, layout } | Motion::Up { column, layout } => {
            let down = matches!(motion, Motion::Down { .. });
            line_step(buf, cursor, down, count)
                .and_then(|target| linewise(display_column(buf, cursor, target, *column, layout)))
        }
        Motion::ScreenDown { column, layout } | Motion::ScreenUp { column, layout } => {
            let down = matches!(motion, Motion::ScreenDown { .. });
            screen::vertical(at, down, *column, layout)
        }
        Motion::ScreenLineStart { layout } => screen::line_start(at, layout),
        Motion::ScreenFirstNonBlank { layout } => screen::row_first_non_blank(at, layout),
        Motion::ScreenLineEnd { layout } => screen::line_end(at, layout),
        Motion::LineDown | Motion::LineUp => {
            line_step(buf, cursor, *motion == Motion::LineDown, count)
                .and_then(|target| linewise(first_non_blank(buf, target)))
        }
        Motion::Underscore => line_step(buf, cursor, true, count - 1)
            .and_then(|target| linewise(line_landing(buf, cursor, target, op))),
        Motion::WordForward => word_forward(at, false),
        Motion::BigWordForward => word_forward(at, true),
        Motion::WordBackward => word_backward(at, false),
        Motion::BigWordBackward => word_backward(at, true),
        Motion::WordEnd => word_end(at, false),
        Motion::BigWordEnd => word_end(at, true),
        Motion::WordEndBackward => word_end_backward(at, false),
        Motion::BigWordEndBackward => word_end_backward(at, true),
        Motion::ParagraphBackward => paragraph(at, false),
        Motion::ParagraphForward => paragraph(at, true),
        Motion::SentenceBackward => sentence(at, false),
        Motion::SentenceForward => sentence(at, true),
        Motion::UnmatchedOpen(open) | Motion::UnmatchedClose(open) => {
            let forward = matches!(motion, Motion::UnmatchedClose(_));
            let close = if *open == '(' { b')' } else { b'}' };
            blocks::unmatched_upto(buf, cursor, *open as u8, close, forward, count)
                .and_then(exclusive)
        }
        Motion::MatchPair => match typed_count {
            Some(percent) => percentage(at, percent),
            None => match_pair(buf, cursor).and_then(inclusive),
        },
        Motion::LineStart => exclusive(buf.line_start(at.line())),
        Motion::FirstNonBlank => exclusive(first_non_blank(buf, at.line()).min(at.last_char())),
        Motion::LineEnd => line_end(at, false),
        Motion::LastNonBlank => line_end(at, true),
        Motion::Column { layout } => exclusive(buf.byte_at_cell(
            at.line(),
            count.saturating_sub(1).into(),
            layout.tab_width,
            layout.allow_eol,
        )),
        Motion::FirstLine => goto_line(at, typed_count, 0),
        Motion::LastLine => goto_line(at, typed_count, buf.last_content_line()),
        Motion::FindChar { ch, till, backward } => find(at, *ch, *till, *backward),
        Motion::Search(query) => search(at, query, false, cancel)?,
        Motion::SearchBackward(query) => search(at, query, true, cancel)?,
        Motion::Mark {
            at: mark, exact, ..
        } => mark.and_then(|mark| to_mark(buf, mark, *exact)),
        Motion::Window { line: target, .. } => target.and_then(|target| {
            linewise(same_column(
                buf,
                cursor,
                target.min(buf.last_content_line()),
            ))
        }),
        // The engine binds these to the find or search they repeat
        // before resolution; unbound, there is nothing to repeat.
        Motion::RepeatFind { .. } | Motion::RepeatSearch { .. } => None,
        Motion::FunctionStart { backward } => oracle
            .and_then(|o| o.function_motion(*backward, false, cursor, count))
            .map(|pos| pos.min(buf.len_bytes()))
            .and_then(exclusive),
        Motion::FunctionEnd { backward } => oracle
            .and_then(|o| o.function_motion(*backward, true, cursor, count))
            .map(|pos| pos.min(buf.len_bytes()))
            .and_then(exclusive),
    })
}

/// `h`: stops at the line's start.
fn left(at: Start<'_>) -> Option<Moved> {
    let mut walk = Walk::new(at.buf, at.cursor);
    for _ in 0..at.count {
        if walk.col() == 0 {
            break;
        }
        walk.dec();
    }
    exclusive(walk.pos)
}

/// `l`: the last character is as far as it goes; an operator that is
/// stopped there takes that character too.
fn right(at: Start<'_>) -> Option<Moved> {
    let last_char = at.last_char();
    let mut pos = at.cursor.min(last_char);
    let mut blocked = false;
    for _ in 0..at.count {
        if pos >= last_char {
            blocked = true;
            break;
        }
        pos = at.buf.cluster_end(pos);
    }
    let line = at.line();
    if at.pending() && blocked && at.buf.line_end(line) > at.buf.line_start(line) {
        inclusive(pos)
    } else {
        exclusive(pos)
    }
}

/// Where a word motion stopped, taken off a line end it moved onto.
fn word_stop(at: Start<'_>, mut walk: Walk<'_>, kind: Kind) -> Option<Moved> {
    let kind = if walk.pos > at.cursor {
        off_line_end(&mut walk, kind, at.pending())
    } else {
        kind
    };
    Some(Moved { to: walk.pos, kind })
}

fn word_forward(at: Start<'_>, big: bool) -> Option<Moved> {
    let mut walk = Walk::new(at.buf, at.cursor);
    let on_text = !matches!(walk.ch(), None | Some(' ' | '\t'));
    if at.op == Some(Op::Change) && on_text {
        // Vim: `cw` on a word is `ce` — the blanks after it stay.
        words::end(&mut walk, at.count, big, true, false);
        return word_stop(at, walk, Kind::Inclusive);
    }
    words::forward(&mut walk, at.count, big, at.pending());
    word_stop(at, walk, Kind::Exclusive)
}

fn word_end(at: Start<'_>, big: bool) -> Option<Moved> {
    let mut walk = Walk::new(at.buf, at.cursor);
    words::end(&mut walk, at.count, big, false, false);
    word_stop(at, walk, Kind::Inclusive)
}

fn word_backward(at: Start<'_>, big: bool) -> Option<Moved> {
    let mut walk = Walk::new(at.buf, at.cursor);
    if !words::backward(&mut walk, at.count, big, false) && at.pending() {
        return None;
    }
    exclusive(walk.pos)
}

fn word_end_backward(at: Start<'_>, big: bool) -> Option<Moved> {
    let mut walk = Walk::new(at.buf, at.cursor);
    if !words::end_backward(&mut walk, at.count, big, false) && at.pending() {
        return None;
    }
    inclusive(walk.pos)
}

/// `{` / `}`.
fn paragraph(at: Start<'_>, forward: bool) -> Option<Moved> {
    let (to, last_line) = blocks::paragraph(at.buf, at.cursor, forward, at.count)?;
    if last_line {
        inclusive(to)
    } else {
        exclusive(to)
    }
}

/// `(` / `)`.
fn sentence(at: Start<'_>, forward: bool) -> Option<Moved> {
    let to = blocks::sentence(at.buf, at.cursor, forward, at.count)?;
    let mut walk = Walk::new(at.buf, to);
    let kind = off_line_end(&mut walk, Kind::Exclusive, at.pending());
    Some(Moved { to: walk.pos, kind })
}

/// `N%`: that percentage of the way through the buffer.
fn percentage(at: Start<'_>, percent: usize) -> Option<Moved> {
    if percent > 100 {
        return None;
    }
    let lines = at.buf.last_content_line() + 1;
    let target = (percent * lines).div_ceil(100).max(1) - 1;
    linewise(same_column(at.buf, at.cursor, target))
}

/// `$`, or `g_` (`trim`): the last (non-blank) character `count - 1`
/// lines down.
fn line_end(at: Start<'_>, trim: bool) -> Option<Moved> {
    let buf = at.buf;
    let target = line_step(buf, at.cursor, true, at.count - 1)?;
    let (start, end) = (buf.line_start(target), buf.line_end(target));
    let mut to = buf
        .cluster_start(buf.clamp_boundary(end.saturating_sub(1)))
        .max(start);
    while trim && to > start && matches!(buf.byte(to), b' ' | b'\t') {
        to = buf.clamp_boundary(to.saturating_sub(1));
    }
    inclusive(to)
}

/// `gg` / `G`: the counted line, else `fallback`.
fn goto_line(at: Start<'_>, typed_count: Option<usize>, fallback: usize) -> Option<Moved> {
    let target = typed_count.map_or(fallback, |n| n.saturating_sub(1));
    let target = target.min(at.buf.last_content_line());
    linewise(same_column(at.buf, at.cursor, target))
}

/// `f` `t` `F` `T`.
fn find(at: Start<'_>, ch: char, till: bool, backward: bool) -> Option<Moved> {
    let target = find_character(at.buf, at.cursor.into(), ch, backward, at.count)?.get();
    match (till, backward) {
        (false, false) => inclusive(target),
        (true, false) => inclusive(at.buf.clamp_boundary(target.saturating_sub(1))),
        (false, true) => exclusive(target),
        (true, true) => exclusive(at.buf.ceil_boundary(target + 1)),
    }
}

/// The next match from `from`, wrapping at the file edge like `n`/`N`.
fn search_wrapping(
    buf: &Buffer,
    from: usize,
    query: &CompiledQuery,
    backward: bool,
) -> Result<Option<SearchMatch>, QueryError> {
    if backward {
        return match search_backward(buf, from, query)? {
            Some(hit) => Ok(Some(hit)),
            // Project rows can have a zero-width hit at EOF.
            None => search_backward(buf, buf.len_bytes().saturating_add(1), query),
        };
    }
    // Let the matcher clamp the start: a project search strictly past
    // EOF must wrap instead of finding EOF again.
    match search_forward(buf, from.saturating_add(1), query)? {
        Some(hit) => Ok(Some(hit)),
        None => search_forward(buf, 0, query),
    }
}

/// `/` `?` `n` `N`. Query errors (cancellation) propagate.
fn search(
    at: Start<'_>,
    query: &CompiledQuery,
    backward: bool,
    cancel: Option<&AtomicBool>,
) -> Result<Option<Moved>, QueryError> {
    let mut target = at.cursor;
    for _ in 0..at.count {
        check_cancel(cancel)?;
        let Some(hit) = search_wrapping(at.buf, target, query, backward)? else {
            return Ok(None);
        };
        target = hit.start.get();
    }
    Ok(exclusive(target))
}

/// `` ` `` (`exact`) and `'`.
fn to_mark(buf: &Buffer, mark: usize, exact: bool) -> Option<Moved> {
    let mark = mark.min(buf.len_bytes());
    if exact {
        return exclusive(mark);
    }
    let line = buf.line_of(mark).min(buf.last_content_line());
    linewise(first_non_blank(buf, line))
}

/// The spec-footer name of a motion.
pub(crate) fn name(motion: &Motion, op: Option<Op>) -> String {
    let fixed = match motion {
        Motion::Left => "left",
        Motion::Right => "right",
        Motion::Down { .. } | Motion::ScreenDown { .. } => "down",
        Motion::Up { .. } | Motion::ScreenUp { .. } => "up",
        Motion::LineDown => "line down",
        Motion::LineUp => "line up",
        Motion::Underscore | Motion::FirstNonBlank => "first non-blank",
        Motion::WordForward if op == Some(Op::Change) => "word forward (change=end)",
        Motion::BigWordForward if op == Some(Op::Change) => "WORD forward (change=end)",
        Motion::WordForward => "word forward",
        Motion::BigWordForward => "WORD forward",
        Motion::WordBackward => "word backward",
        Motion::BigWordBackward => "WORD backward",
        Motion::WordEnd => "word end",
        Motion::BigWordEnd => "WORD end",
        Motion::WordEndBackward => "word end backward",
        Motion::BigWordEndBackward => "WORD end backward",
        Motion::ParagraphForward => "paragraph forward",
        Motion::ParagraphBackward => "paragraph backward",
        Motion::SentenceForward => "sentence forward",
        Motion::SentenceBackward => "sentence backward",
        Motion::UnmatchedOpen(_) => "unmatched open",
        Motion::UnmatchedClose(_) => "unmatched close",
        Motion::MatchPair => "match pair %",
        Motion::LineStart | Motion::ScreenLineStart { .. } => "line start",
        Motion::LineEnd | Motion::ScreenLineEnd { .. } => "line end",
        Motion::ScreenFirstNonBlank { .. } => "first non-blank",
        Motion::LastNonBlank => "last non-blank",
        Motion::Column { .. } => "column",
        Motion::FirstLine => "gg",
        Motion::LastLine => "G",
        Motion::Window { .. } => "window line",
        Motion::RepeatFind { .. } => "repeat find",
        Motion::RepeatSearch { .. } => "repeat search",
        Motion::FunctionStart { backward: false } => "next function start",
        Motion::FunctionStart { backward: true } => "previous function start",
        Motion::FunctionEnd { backward: false } => "next function end",
        Motion::FunctionEnd { backward: true } => "previous function end",
        Motion::FindChar { ch, till, .. } => {
            return format!("{} '{ch}'", if *till { "till" } else { "find" });
        }
        Motion::Search(query) => return format!("search /{}", query.source()),
        Motion::SearchBackward(query) => return format!("search ?{}", query.source()),
        Motion::Mark { name, exact, .. } => {
            return format!("mark {}{name}", if *exact { '`' } else { '\'' });
        }
    };
    fixed.to_owned()
}
