//! Where each motion goes and how an operator reads it (exclusive,
//! inclusive, linewise) — one arm per motion, each following the Vim
//! command it implements (`nv_*` in normal.c).

use std::sync::atomic::AtomicBool;
use strop_core::Buffer;

use super::walk::Walk;
use super::{blocks, check_cancel, find_character, match_pair, words, Kind, StructuralOracle};
use crate::query::{search_backward, search_forward, QueryError};
use crate::types::{Motion, Op};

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
    let pending = op.is_some();
    let line = buf.line_of(cursor).min(buf.last_content_line());
    let (line_start, line_end) = (buf.line_start(line), buf.line_end(line));
    // the line's last character: a base with its composing marks is one
    // (on an empty line the step back is bounded by the line's start)
    let last_char = {
        let mut walk = Walk::new(buf, line_end);
        walk.dec();
        walk.pos.max(line_start)
    };
    Ok(match motion {
        Motion::Left => {
            let mut walk = Walk::new(buf, cursor);
            for _ in 0..count {
                if walk.col() == 0 {
                    break;
                }
                walk.dec();
            }
            exclusive(walk.pos)
        }
        Motion::Right => {
            // The last character is as far as `l` goes; an operator that
            // is stopped there takes that character too.
            let mut pos = cursor.min(last_char);
            let mut blocked = false;
            for _ in 0..count {
                if pos >= last_char {
                    blocked = true;
                    break;
                }
                pos = buf.cluster_end(pos);
            }
            if pending && blocked && line_end > line_start {
                inclusive(pos)
            } else {
                exclusive(pos)
            }
        }
        Motion::Down { column, layout } | Motion::Up { column, layout } => {
            let down = matches!(motion, Motion::Down { .. });
            let Some(target) = line_step(buf, cursor, down, count) else {
                return Ok(None);
            };
            linewise(display_column(buf, cursor, target, *column, layout))
        }
        Motion::ScreenDown { column, layout } | Motion::ScreenUp { column, layout } => {
            let down = matches!(motion, Motion::ScreenDown { .. });
            if layout.wrap.wrap && layout.wrap_width > 0 {
                let target = wrap_vertical(buf, cursor, down, count, *column, layout, pending)?;
                return Ok(target.and_then(exclusive));
            }
            let Some(target) = line_step(buf, cursor, down, count) else {
                return Ok(None);
            };
            // unlike j/k, an operator is cancelled when the count runs out
            if pending && target.abs_diff(line) < count {
                return Ok(None);
            }
            let wanted = column.unwrap_or_else(|| shown_cell(buf, cursor, layout.tab_width));
            exclusive(buf.byte_at_cell(target, wanted, layout.tab_width, layout.allow_eol))
        }
        Motion::ScreenLineStart { layout } => {
            if layout.wrap.wrap && layout.wrap_width > 0 {
                let slice = buf.text().byte_slice(line_start..line_end);
                let segs = strop_core::layout::wrap_line(
                    slice,
                    layout.wrap_width,
                    layout.tab_width,
                    layout.wrap,
                );
                let (seg_idx, _) = strop_core::layout::byte_to_visual_in(
                    slice,
                    &segs,
                    cursor.saturating_sub(line_start),
                    layout.wrap_width,
                    layout.tab_width,
                    true,
                );
                return Ok(exclusive(line_start + segs[seg_idx].start_byte));
            }
            exclusive(line_start)
        }
        Motion::ScreenFirstNonBlank { layout } => {
            if layout.wrap.wrap && layout.wrap_width > 0 {
                let slice = buf.text().byte_slice(line_start..line_end);
                let segs = strop_core::layout::wrap_line(
                    slice,
                    layout.wrap_width,
                    layout.tab_width,
                    layout.wrap,
                );
                let (seg_idx, _) = strop_core::layout::byte_to_visual_in(
                    slice,
                    &segs,
                    cursor.saturating_sub(line_start),
                    layout.wrap_width,
                    layout.tab_width,
                    true,
                );
                let seg = segs[seg_idx];
                let s = line_start + seg.start_byte;
                let e = line_start + seg.end_byte;
                let seg_last = if e > s {
                    buf.cluster_start(buf.clamp_boundary(e - 1)).max(s)
                } else {
                    s
                };
                let to = (s..e)
                    .find(|&at| !matches!(buf.byte(at), b' ' | b'\t'))
                    .unwrap_or(seg_last)
                    .min(seg_last);
                return Ok(exclusive(to));
            }
            exclusive(first_non_blank(buf, line).min(last_char))
        }
        Motion::ScreenLineEnd { layout } => {
            if layout.wrap.wrap && layout.wrap_width > 0 {
                let Some((target_line, seg_start, seg_end)) =
                    wrap_step_segment(buf, cursor, true, count - 1, layout)
                else {
                    return Ok(None);
                };
                let start = buf.line_start(target_line) + seg_start;
                let end = buf.line_start(target_line) + seg_end;
                let to = if end > start {
                    buf.cluster_start(buf.clamp_boundary(end - 1)).max(start)
                } else {
                    start
                };
                return Ok(inclusive(to));
            }
            let Some(target) = line_step(buf, cursor, true, count - 1) else {
                return Ok(None);
            };
            let (start, end) = (buf.line_start(target), buf.line_end(target));
            let to = buf
                .cluster_start(buf.clamp_boundary(end.saturating_sub(1)))
                .max(start);
            inclusive(to)
        }
        Motion::LineDown | Motion::LineUp => {
            let Some(target) = line_step(buf, cursor, *motion == Motion::LineDown, count) else {
                return Ok(None);
            };
            linewise(first_non_blank(buf, target))
        }
        Motion::Underscore => {
            let Some(target) = line_step(buf, cursor, true, count - 1) else {
                return Ok(None);
            };
            linewise(line_landing(buf, cursor, target, op))
        }
        Motion::WordForward | Motion::BigWordForward => {
            let big = matches!(motion, Motion::BigWordForward);
            let mut walk = Walk::new(buf, cursor);
            let mut kind = Kind::Exclusive;
            let on_text = !matches!(walk.ch(), None | Some(' ' | '\t'));
            if op == Some(Op::Change) && on_text {
                // Vim: `cw` on a word is `ce` — the blanks after it stay.
                words::end(&mut walk, count, big, true, false);
                kind = Kind::Inclusive;
            } else {
                words::forward(&mut walk, count, big, pending);
            }
            if walk.pos > cursor {
                kind = off_line_end(&mut walk, kind, pending);
            }
            Some(Moved { to: walk.pos, kind })
        }
        Motion::WordBackward | Motion::BigWordBackward => {
            let big = matches!(motion, Motion::BigWordBackward);
            let mut walk = Walk::new(buf, cursor);
            if !words::backward(&mut walk, count, big, false) && pending {
                return Ok(None);
            }
            exclusive(walk.pos)
        }
        Motion::WordEnd | Motion::BigWordEnd => {
            let big = matches!(motion, Motion::BigWordEnd);
            let mut walk = Walk::new(buf, cursor);
            words::end(&mut walk, count, big, false, false);
            let mut kind = Kind::Inclusive;
            if walk.pos > cursor {
                kind = off_line_end(&mut walk, kind, pending);
            }
            Some(Moved { to: walk.pos, kind })
        }
        Motion::WordEndBackward | Motion::BigWordEndBackward => {
            let big = matches!(motion, Motion::BigWordEndBackward);
            let mut walk = Walk::new(buf, cursor);
            if !words::end_backward(&mut walk, count, big, false) && pending {
                return Ok(None);
            }
            inclusive(walk.pos)
        }
        Motion::ParagraphBackward | Motion::ParagraphForward => {
            let forward = matches!(motion, Motion::ParagraphForward);
            match blocks::paragraph(buf, cursor, forward, count) {
                Some((to, true)) => inclusive(to),
                Some((to, false)) => exclusive(to),
                None => None,
            }
        }
        Motion::SentenceBackward | Motion::SentenceForward => {
            let forward = matches!(motion, Motion::SentenceForward);
            let Some(to) = blocks::sentence(buf, cursor, forward, count) else {
                return Ok(None);
            };
            let mut walk = Walk::new(buf, to);
            let kind = off_line_end(&mut walk, Kind::Exclusive, pending);
            Some(Moved { to: walk.pos, kind })
        }
        Motion::UnmatchedOpen(open) | Motion::UnmatchedClose(open) => {
            let forward = matches!(motion, Motion::UnmatchedClose(_));
            let close = if *open == '(' { b')' } else { b'}' };
            blocks::unmatched_upto(buf, cursor, *open as u8, close, forward, count)
                .and_then(exclusive)
        }
        Motion::MatchPair => match typed_count {
            // N%: that percentage of the way through the buffer.
            Some(percent) if percent > 100 => None,
            Some(percent) => {
                let lines = buf.last_content_line() + 1;
                let target = (percent * lines).div_ceil(100).max(1) - 1;
                linewise(same_column(buf, cursor, target))
            }
            None => match_pair(buf, cursor).and_then(inclusive),
        },
        Motion::LineStart => exclusive(line_start),
        Motion::FirstNonBlank => exclusive(first_non_blank(buf, line).min(last_char)),
        Motion::LineEnd | Motion::LastNonBlank => {
            let Some(target) = line_step(buf, cursor, true, count - 1) else {
                return Ok(None);
            };
            let (start, end) = (buf.line_start(target), buf.line_end(target));
            let mut to = buf
                .cluster_start(buf.clamp_boundary(end.saturating_sub(1)))
                .max(start);
            if *motion == Motion::LastNonBlank {
                while to > start && matches!(buf.byte(to), b' ' | b'\t') {
                    to = buf.clamp_boundary(to.saturating_sub(1));
                }
            }
            inclusive(to)
        }
        Motion::Column { layout } => exclusive(buf.byte_at_cell(
            line,
            count.saturating_sub(1).into(),
            layout.tab_width,
            layout.allow_eol,
        )),
        Motion::FirstLine | Motion::LastLine => {
            let target = match (motion, typed_count) {
                (_, Some(n)) => n.saturating_sub(1),
                (Motion::FirstLine, None) => 0,
                (_, None) => buf.last_content_line(),
            };
            linewise(same_column(
                buf,
                cursor,
                target.min(buf.last_content_line()),
            ))
        }
        Motion::FindChar { ch, till, backward } => {
            let Some(target) = find_character(buf, cursor.into(), *ch, *backward, count) else {
                return Ok(None);
            };
            let target = target.get();
            match (till, backward) {
                (false, false) => inclusive(target),
                (true, false) => inclusive(buf.clamp_boundary(target.saturating_sub(1))),
                (false, true) => exclusive(target),
                (true, true) => exclusive(buf.ceil_boundary(target + 1)),
            }
        }
        Motion::Search(query) | Motion::SearchBackward(query) => {
            let backward = matches!(motion, Motion::SearchBackward(_));
            let mut target = cursor;
            for _ in 0..count {
                check_cancel(cancel)?;
                // wrap at the file edge like `n`/`N`; query errors
                // (cancellation) propagate as Err
                let hit = if backward {
                    match search_backward(buf, target, query)? {
                        Some(hit) => Some(hit),
                        // Project rows can have a zero-width hit at EOF.
                        None => search_backward(buf, buf.len_bytes().saturating_add(1), query)?,
                    }
                } else {
                    // Let the matcher clamp the start: a project search
                    // strictly past EOF must wrap instead of finding EOF again.
                    match search_forward(buf, target.saturating_add(1), query)? {
                        Some(hit) => Some(hit),
                        None => search_forward(buf, 0, query)?,
                    }
                };
                let Some(hit) = hit else {
                    return Ok(None);
                };
                target = hit.start.get();
            }
            exclusive(target)
        }
        Motion::Mark { at, exact, .. } => match (at, exact) {
            (None, _) => None,
            (Some(at), true) => exclusive((*at).min(buf.len_bytes())),
            (Some(at), false) => linewise(first_non_blank(
                buf,
                buf.line_of((*at).min(buf.len_bytes()))
                    .min(buf.last_content_line()),
            )),
        },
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

/// Step `steps` display rows down (`down = true`) or up (`down = false`) from
/// `cursor` under soft line-wrap, returning `(target_line, seg_start, seg_end)`.
fn wrap_step_segment(
    buf: &Buffer,
    cursor: usize,
    down: bool,
    steps: usize,
    layout: &crate::ScreenLayout,
) -> Option<(usize, usize, usize)> {
    let last_line = buf.last_content_line();
    let mut cur_line = buf.line_of(cursor).min(last_line);
    let line_start = buf.line_start(cur_line);
    let slice = buf.text().byte_slice(line_start..buf.line_end(cur_line));
    let mut segs =
        strop_core::layout::wrap_line(slice, layout.wrap_width, layout.tab_width, layout.wrap);
    let (mut cur_seg, _) = strop_core::layout::byte_to_visual_in(
        slice,
        &segs,
        cursor.saturating_sub(line_start),
        layout.wrap_width,
        layout.tab_width,
        true,
    );
    let mut moved = 0usize;
    while moved < steps {
        if down {
            if cur_seg + 1 < segs.len() {
                cur_seg += 1;
            } else if cur_line < last_line {
                cur_line += 1;
                let s = buf.line_start(cur_line);
                let next_slice = buf.text().byte_slice(s..buf.line_end(cur_line));
                segs = strop_core::layout::wrap_line(
                    next_slice,
                    layout.wrap_width,
                    layout.tab_width,
                    layout.wrap,
                );
                cur_seg = 0;
            } else {
                break;
            }
        } else if cur_seg > 0 {
            cur_seg -= 1;
        } else if cur_line > 0 {
            cur_line -= 1;
            let s = buf.line_start(cur_line);
            let prev_slice = buf.text().byte_slice(s..buf.line_end(cur_line));
            segs = strop_core::layout::wrap_line(
                prev_slice,
                layout.wrap_width,
                layout.tab_width,
                layout.wrap,
            );
            cur_seg = segs.len().saturating_sub(1);
        } else {
            break;
        }
        moved += 1;
    }
    let seg = segs[cur_seg];
    Some((cur_line, seg.start_byte, seg.end_byte))
}

/// Resolve `gj` / `gk` under soft line-wrap, preserving desired visual column.
fn wrap_vertical(
    buf: &Buffer,
    cursor: usize,
    down: bool,
    count: usize,
    column: Option<strop_core::id::DisplayColumn>,
    layout: &crate::ScreenLayout,
    pending: bool,
) -> Result<Option<usize>, QueryError> {
    let last_line = buf.last_content_line();
    let mut cur_line = buf.line_of(cursor).min(last_line);
    let line_start = buf.line_start(cur_line);
    let slice = buf.text().byte_slice(line_start..buf.line_end(cur_line));
    let mut segs =
        strop_core::layout::wrap_line(slice, layout.wrap_width, layout.tab_width, layout.wrap);
    let (mut cur_seg, cur_vcol) = strop_core::layout::byte_to_visual_in(
        slice,
        &segs,
        cursor.saturating_sub(line_start),
        layout.wrap_width,
        layout.tab_width,
        true,
    );
    let wanted = column.map_or(cur_vcol, |c| c.get());
    let mut moved = 0usize;
    while moved < count {
        if down {
            if cur_seg + 1 < segs.len() {
                cur_seg += 1;
            } else if cur_line < last_line {
                cur_line += 1;
                let s = buf.line_start(cur_line);
                let next_slice = buf.text().byte_slice(s..buf.line_end(cur_line));
                segs = strop_core::layout::wrap_line(
                    next_slice,
                    layout.wrap_width,
                    layout.tab_width,
                    layout.wrap,
                );
                cur_seg = 0;
            } else {
                break;
            }
        } else if cur_seg > 0 {
            cur_seg -= 1;
        } else if cur_line > 0 {
            cur_line -= 1;
            let s = buf.line_start(cur_line);
            let prev_slice = buf.text().byte_slice(s..buf.line_end(cur_line));
            segs = strop_core::layout::wrap_line(
                prev_slice,
                layout.wrap_width,
                layout.tab_width,
                layout.wrap,
            );
            cur_seg = segs.len().saturating_sub(1);
        } else {
            break;
        }
        moved += 1;
    }
    if moved == 0 || (pending && moved < count) {
        return Ok(None);
    }
    let target_start = buf.line_start(cur_line);
    let target_slice = buf.text().byte_slice(target_start..buf.line_end(cur_line));
    let rel = strop_core::layout::visual_to_byte_in(
        target_slice,
        &segs,
        cur_seg,
        wanted,
        layout.tab_width,
        layout.allow_eol,
    );
    Ok(Some(target_start + rel))
}
