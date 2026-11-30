//! Surround at every cursor (pending-key cards RFC §3): `md` `mr` `ms` in
//! Normal and `ms` in Visual. Each cursor resolves its own pair (the
//! grammar's `Resolved::pair`, which the preview paints); the delimiter
//! edits of every cursor are one batch — sorted, filtered by the kernel's
//! `keep_disjoint`, admitted by `validate_batch` inside `apply` — and one
//! undo step. Every cursor then lands with the kernel's `offsets`.

use strop_core::{Range, Replacement};
use strop_grammar::{self as grammar, Command, Target};

use crate::editor::{Editor, Mode};

/// One delimiter edit: replace `start..end` with `text`, for `cursor`.
struct Delimiter {
    start: usize,
    end: usize,
    text: String,
    cursor: usize,
    opening: bool,
}

/// The delimiters a key names when wrapping: the table's pair, else the
/// punctuation itself on both sides.
fn wrap(key: char) -> (String, String) {
    let (open, close) = grammar::pair(key).unwrap_or((key, key));
    (open.to_string(), close.to_string())
}

/// `md(` / `mr("` / `msiw(` at every cursor.
pub(crate) fn surround(editor: &mut Editor, typed: &Command) {
    let command = match crate::editor::normal::bind::bind_command(editor, typed) {
        Ok(bound) => bound.into_owned(),
        Err(message) => {
            editor.message = message;
            return;
        }
    };
    let cursors = editor.all_cursors();
    let resolutions = match editor.resolved_many(&command, &cursors) {
        Ok(resolutions) => resolutions,
        // a refused query surfaces its error: surround never guesses past one
        Err(error) => {
            editor.message = error;
            return;
        }
    };
    let (open, close) = match &command.target {
        Target::SurroundDelete(_) => (String::new(), String::new()),
        Target::SurroundChange { to, .. } => wrap(*to),
        Target::SurroundAdd { ch, .. } => wrap(*ch),
        _ => return,
    };
    let mut edits = Vec::with_capacity(2 * resolutions.len());
    for (cursor, resolved) in resolutions.iter().enumerate() {
        let Some((first, second)) = resolved.as_ref().and_then(|resolved| resolved.pair) else {
            continue;
        };
        edits.push(Delimiter {
            start: first.start.get(),
            end: first.end.get(),
            text: open.clone(),
            cursor,
            opening: true,
        });
        edits.push(Delimiter {
            start: second.start.get(),
            end: second.end.get(),
            text: close.clone(),
            cursor,
            opening: false,
        });
    }
    if edits.is_empty() {
        editor.message = "no surrounding pair here".into();
        return;
    }
    let past_open = matches!(command.target, Target::SurroundAdd { .. });
    if apply_batch(editor, edits, cursors.len(), past_open) {
        editor.flash(Range::charwise(editor.head(), editor.head()));
        super::edits::record_keys(editor, command.keys.clone());
    }
}

/// Visual `ms<c>`: wrap every selection. A linewise selection puts each
/// delimiter on its own line and indents the body one level.
pub(crate) fn visual_surround(editor: &mut Editor, key: char) -> bool {
    let (open, close) = wrap(key);
    let linewise = editor.mode == Mode::VisualLine;
    let mut selections = vec![editor.sels().primary()];
    selections.extend_from_slice(editor.extra_selections());
    let mut edits = Vec::with_capacity(2 * selections.len());
    for (cursor, selection) in selections.iter().enumerate() {
        if linewise {
            line_edits(editor, *selection, &open, &close, cursor, &mut edits);
        } else {
            let (start, end) = match editor.mode {
                Mode::VisualBlock => match editor.visual_range() {
                    Some(range) => (range.start.get(), range.end.get()),
                    None => continue,
                },
                _ => editor.selection_span(*selection),
            };
            edits.push(Delimiter {
                start,
                end: start,
                text: open.clone(),
                cursor,
                opening: true,
            });
            edits.push(Delimiter {
                start: end,
                end,
                text: close.clone(),
                cursor,
                opening: false,
            });
        }
    }
    editor.mode = Mode::Normal;
    !edits.is_empty() && apply_batch(editor, edits, selections.len(), !linewise)
}

/// `V ms{`: `{` on a line of its own above the selected lines at their
/// indent, `}` below them, and the body indented one level.
fn line_edits(
    editor: &Editor,
    selection: strop_core::selection::Selection,
    open: &str,
    close: &str,
    cursor: usize,
    edits: &mut Vec<Delimiter>,
) {
    let buf = editor.buf();
    let (low, high) = selection.range();
    let (first, last) = (buf.line_of(low), buf.line_of(high));
    let indent: String = buf
        .line_text(first)
        .chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect();
    let unit = editor.cur_indent().units(1);
    for line in first..=last {
        let at = buf.line_start(line);
        let blank = buf.line_text(line).trim().is_empty();
        let text = match (line == first, blank) {
            (true, true) => format!("{indent}{open}\n"),
            (true, false) => format!("{indent}{open}\n{unit}"),
            (false, true) => continue,
            (false, false) => unit.clone(),
        };
        edits.push(Delimiter {
            start: at,
            end: at,
            text,
            cursor,
            opening: line == first,
        });
    }
    let end = buf.line_end(last);
    edits.push(Delimiter {
        start: end,
        end,
        text: format!("\n{indent}{close}"),
        cursor,
        opening: false,
    });
}

/// One edit of the batch: the bytes it replaces, its text, and which
/// cursor's opening delimiter starts where inside that text.
struct Joined {
    start: usize,
    end: usize,
    text: String,
    /// `(cursor, offset in text, length)` of each opening delimiter.
    openings: Vec<(usize, usize, usize)>,
}

/// Apply the delimiter edits of every cursor as one batch and land each
/// cursor on its opening delimiter (`past_open`: just after it). Two
/// cursors in one pair change it once; inserts at one place join, closing
/// text first. A cursor with no pair keeps its place. False when nothing
/// applied.
fn apply_batch(
    editor: &mut Editor,
    mut edits: Vec<Delimiter>,
    cursors: usize,
    past_open: bool,
) -> bool {
    edits.sort_by_key(|edit| (edit.start, edit.end, edit.opening));
    let mut joined: Vec<Joined> = Vec::with_capacity(edits.len());
    for edit in edits {
        let place = (edit.start, edit.end);
        let opening = |offset: usize| {
            if edit.opening {
                vec![(edit.cursor, offset, edit.text.len())]
            } else {
                Vec::new()
            }
        };
        match joined.last_mut() {
            // the same edit from another cursor: that pair changes once
            Some(last) if (last.start, last.end) == place && last.text == edit.text => {
                last.openings.extend(opening(0));
            }
            // two inserts at one place become one
            Some(last) if (last.start, last.end) == place && edit.start == edit.end => {
                let offset = last.text.len();
                last.text.push_str(&edit.text);
                last.openings.extend(opening(offset));
            }
            _ => joined.push(Joined {
                start: edit.start,
                end: edit.end,
                openings: opening(0),
                text: edit.text,
            }),
        }
    }
    let ranges: Vec<(usize, usize)> = joined.iter().map(|edit| (edit.start, edit.end)).collect();
    let mut keep = vec![false; ranges.len()];
    strop_kernel::editmap::keep_disjoint(&ranges, &mut keep);
    let kept: Vec<&Joined> = joined
        .iter()
        .zip(&keep)
        .filter_map(|(edit, keep)| keep.then_some(edit))
        .collect();
    let origins = editor.all_cursors();
    let changes = crate::editor::transact::ChangeSet {
        edits: kept
            .iter()
            .map(|edit| Replacement::new(Range::charwise(edit.start, edit.end), edit.text.clone()))
            .collect(),
        undo_open: false,
    };
    if let Err(error) = editor.apply(editor.current(), editor.buf().revision(), changes) {
        editor.message = error.to_string();
        return false;
    }
    // where each kept edit starts once the whole batch is applied
    let batch: Vec<(usize, usize, usize)> = kept
        .iter()
        .map(|edit| (edit.start, edit.end, edit.text.len()))
        .collect();
    let mut starts = vec![0; batch.len()];
    strop_kernel::selections::offsets(&batch, &mut starts);
    // a cursor with no pair moves with the text around it
    let moved = |old: usize| match batch.partition_point(|&(start, _, _)| start <= old) {
        0 => old,
        k => {
            let (_, end, len) = batch[k - 1];
            starts[k - 1] + if old >= end { len + (old - end) } else { 0 }
        }
    };
    let mut heads: Vec<usize> = (0..cursors)
        .map(|cursor| moved(origins.get(cursor).copied().unwrap_or(0)))
        .collect();
    for (at, edit) in kept.iter().enumerate() {
        for &(cursor, offset, len) in &edit.openings {
            if let Some(head) = heads.get_mut(cursor) {
                *head = starts[at] + offset + if past_open { len } else { 0 };
            }
        }
    }
    let mut heads = heads.into_iter();
    let primary = heads.next().unwrap_or(0);
    editor.sels_mut().collapse_primary(primary);
    editor.sels_mut().set_extras(heads);
    editor.clamp_cursor();
    editor.merge_cursors();
    true
}
