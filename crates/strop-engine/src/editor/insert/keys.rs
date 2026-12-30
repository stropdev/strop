//! Insert-mode editing keys beyond typing: `Ctrl-W`, `Ctrl-U`, `Ctrl-T`,
//! `Ctrl-D`, `Ctrl-O`, and Replace mode (`R`).

use strop_core::frontend_input::Key;
use strop_core::id::{ByteOffset, DisplayColumn};
use strop_core::Range;

use crate::editor::Editor;
use crate::world::structural_indent::Edit;
use crate::world::Mode;

/// What the Insert keys beyond typing remember between keys.
#[derive(Debug, Default)]
pub(crate) struct InsertKeys {
    /// `Ctrl-R` is waiting for its register name.
    pub(crate) register: bool,
    /// Where this Insert session's typing began: `Ctrl-W` and `Ctrl-U`
    /// stop there once.
    pub(crate) origin: Option<usize>,
    /// `Ctrl-O` is waiting for its one Normal command.
    pub(crate) one_command: Option<OneCommand>,
    /// Replace mode (`R`): what each typed character replaced (`None`
    /// for one appended at the line's end), newest last.
    pub(crate) replaced: Option<Vec<Option<char>>>,
    /// The session's undo step, closed when Insert ends.
    pub(crate) step: Option<crate::editor::transact::Step>,
}

/// `Ctrl-O` waiting for its one Normal command.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OneCommand {
    /// The line the cursor stood past the last character of, if it did.
    at_line_end: Option<usize>,
    /// The `Ctrl-O` key itself has passed.
    armed: bool,
}

/// How far back a deleting key reaches.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Back {
    /// `Ctrl-W`: the word before the cursor.
    Word,
    /// `Ctrl-U`: everything typed on this line, else the line's text.
    Line,
}

/// Where `Ctrl-W` / `Ctrl-U` at `pos` deletes back to. Both stop once
/// at the place this Insert session began, as Vim's do.
fn back_target(editor: &Editor, pos: usize, back: Back) -> usize {
    let buf = editor.buf();
    let line_start = buf.line_start(buf.line_of(pos));
    let blank = |at: usize| matches!(buf.byte(at), b' ' | b'\t');
    let mut floor = line_start;
    if back == Back::Line {
        // autoindent keeps the indent when the cursor is past it
        let mut indent = line_start;
        while indent < pos && blank(indent) {
            indent += 1;
        }
        if indent < pos {
            floor = indent;
        }
    }
    // the origin is the primary caret's: another cursor's edits shift
    // text under it, so it is clamped onto a character before it bounds
    // anything
    if let Some(origin) = editor
        .editing
        .insert_session
        .insert_keys
        .origin
        .filter(|origin| pos == editor.head() && *origin < pos)
    {
        floor = floor.max(buf.ceil_boundary(origin).min(pos));
    }
    if back == Back::Line {
        return floor;
    }
    let mut at = pos;
    while at > floor && blank(at - 1) {
        at -= 1;
    }
    let class = |at: usize| {
        let start = buf.clamp_boundary(at);
        let c = buf.text().char(buf.text().byte_to_char(start));
        (start, strop_grammar::is_keyword(c), c.is_whitespace())
    };
    if at > floor {
        let (_, word, _) = class(at - 1);
        while at > floor {
            let (start, is_word, is_space) = class(at - 1);
            if is_space || is_word != word {
                break;
            }
            at = start;
        }
    }
    at.max(floor)
}

/// `Ctrl-W` / `Ctrl-U` at every cursor. At a line's start they join
/// it to the line above, like Backspace.
pub(crate) fn insert_delete_back(editor: &mut Editor, back: Back) {
    let mut positions = editor.all_cursors();
    positions.sort_unstable();
    positions.dedup();
    let line_start = |pos: usize| editor.buf().line_start(editor.buf().line_of(pos));
    if positions.iter().all(|&pos| pos == line_start(pos)) {
        editor.feed_insert(Key::Backspace);
        return;
    }
    let edits: Vec<Edit> = positions
        .iter()
        .filter_map(|&pos| {
            let start = back_target(editor, pos, back);
            (start < pos).then(|| Edit {
                cursor: ByteOffset::new(pos),
                start: ByteOffset::new(start),
                end: ByteOffset::new(pos),
                text: String::new(),
                landing: 0,
            })
        })
        .collect();
    let removed = edits
        .iter()
        .find(|edit| edit.cursor.get() == editor.head())
        .map_or(0, |edit| {
            editor
                .buf()
                .text()
                .byte_slice(edit.start.get()..edit.end.get())
                .len_chars()
        });
    if edits.is_empty() {
        return;
    }
    editor.apply_indentation(&edits);
    if let Some(recording) = &mut editor.editing.insert_session.recording_insert {
        for _ in 0..removed {
            recording.pop();
        }
    }
    // the stop at the session's start is spent
    if editor
        .editing
        .insert_session
        .insert_keys
        .origin
        .is_some_and(|origin| origin >= editor.head())
    {
        editor.editing.insert_session.insert_keys.origin = None;
    }
}

/// `Ctrl-T` / `Ctrl-D`: indent or dedent the cursor's line by one
/// unit; the cursor keeps its place in the text.
pub(crate) fn insert_shift(editor: &mut Editor, right: bool) {
    let head = editor.head();
    let line = editor.buf().line_of(head);
    let start = editor.buf().line_start(line);
    let before = editor.buf().line_end(line) - start;
    editor.apply_indent(Range::charwise(start, start + 1), right, 1);
    let after = editor.buf().line_end(line) - start;
    let moved = (head as isize + after as isize - before as isize).max(start as isize);
    editor.set_head(moved as usize);
    editor.clamp_cursor();
}

/// `Ctrl-O`: one Normal-mode command, then back to Insert.
pub(crate) fn insert_one_command(editor: &mut Editor) {
    let line = editor.buf().line_of(editor.head());
    editor.editing.insert_session.insert_keys.one_command = Some(OneCommand {
        at_line_end: (editor.head() >= editor.buf().line_end(line)).then_some(line),
        armed: false,
    });
    editor.world.mode = Mode::Normal;
    // stepping back onto the last character keeps the wanted column
    let wanted = editor.view().desired_column;
    editor.clamp_cursor();
    editor.view_mut().desired_column = wanted;
}

/// After a key in Normal mode: if it completed the one command
/// `Ctrl-O` allowed, Insert resumes where that command left the cursor.
pub(crate) fn resume_insert(editor: &mut Editor) {
    let Some(one) = editor
        .editing
        .insert_session
        .insert_keys
        .one_command
        .as_mut()
    else {
        return;
    };
    if !one.armed {
        // this is the `Ctrl-O` key itself
        one.armed = true;
        return;
    }
    let at_end = one.at_line_end;
    // Vim: `$` (and any motion after it) wants the end of the line
    let wants_end = editor.view().desired_column == Some(DisplayColumn::new(usize::MAX));
    if editor.world.mode == Mode::Insert {
        editor.editing.insert_session.insert_keys.one_command = None;
        return;
    }
    if editor.world.mode != Mode::Normal
        || !editor.editing.walker.is_ground()
        || editor.cmdline.is_open()
    {
        return;
    }
    editor.editing.insert_session.insert_keys.one_command = None;
    // the command may have moved the caret or edited anywhere: Insert
    // resumes as a new insert, with a fresh origin (vim's Insstart)
    editor.editing.insert_session.insert_keys.origin = None;
    editor.world.mode = Mode::Insert;
    let line = editor.buf().line_of(editor.head());
    let line_end = editor.buf().line_end(line);
    // the cursor stood past the last character of this line, or the
    // command asked for the line's end: it goes past the last character
    // if the command left it on that character
    let past_end = at_end == Some(line) || wants_end;
    if past_end
        && editor.head() < line_end
        && editor.buf().ceil_boundary(editor.head() + 1) >= line_end
    {
        let wanted = editor.view().desired_column;
        editor.set_head(line_end);
        // a wanted line end stays wanted for the next `Ctrl-O j`
        editor.view_mut().desired_column = wanted;
    }
}

/// `R`: Insert mode that types over the text.
pub(crate) fn enter_replace(editor: &mut Editor) {
    editor.sels_mut().collapse_extras();
    editor.enter_insert_from("i", None);
    editor.editing.insert_session.insert_keys.replaced = Some(Vec::new());
    crate::editor::normal::edits::record_keys(editor, "R".into());
}

/// One character typed in Replace mode: it takes the place of the
/// character under the cursor, or is appended at the line's end.
pub(crate) fn replace_typed(editor: &mut Editor, c: char) {
    let head = editor.head();
    let line_end = editor.buf().line_end(editor.buf().line_of(head));
    let mut over = None;
    let mut end = head;
    if head < line_end {
        end = editor.buf().ceil_boundary(head + 1);
        over = editor
            .buf()
            .slice_string(Range::charwise(head, end))
            .chars()
            .next();
    }
    let mut bytes = [0u8; 4];
    let typed =
        strop_core::Replacement::new(Range::charwise(head, end), &*c.encode_utf8(&mut bytes));
    if !editor.apply_here(vec![typed]) {
        return;
    }
    editor.set_head(head + c.len_utf8());
    if let Some(replaced) = &mut editor.editing.insert_session.insert_keys.replaced {
        replaced.push(over);
    }
    if let Some(recording) = &mut editor.editing.insert_session.recording_insert {
        recording.push(c);
    }
}

/// Backspace in Replace mode: the character typed last gives its
/// place back to what it replaced. Past the typed text it only moves.
pub(crate) fn replace_backspace(editor: &mut Editor) {
    let head = editor.head();
    let line_start = editor.buf().line_start(editor.buf().line_of(head));
    if head == line_start {
        return;
    }
    let start = editor.buf().clamp_boundary(head - 1);
    if let Some(original) = editor
        .editing
        .insert_session
        .insert_keys
        .replaced
        .as_mut()
        .and_then(Vec::pop)
    {
        let mut bytes = [0u8; 4];
        let back = original.map_or("", |original| &*original.encode_utf8(&mut bytes));
        let restored = strop_core::Replacement::new(Range::charwise(start, head), back);
        if !editor.apply_here(vec![restored]) {
            return;
        }
        if let Some(recording) = &mut editor.editing.insert_session.recording_insert {
            recording.pop();
        }
    }
    editor.set_head(start);
}

/// `Esc`: a counted insert first replays its remaining copies; then Normal
/// mode resumes and the session's undo step closes.
pub(crate) fn leave_insert(editor: &mut Editor) {
    let count = std::mem::replace(&mut editor.editing.insert_session.insert_count, 1);
    if count > 1 {
        replay_count(editor, count);
        return;
    }
    editor.editing.insert_session.last_insert_replay = editor
        .editing
        .insert_session
        .insert_replay
        .take()
        .unwrap_or_default();
    editor.world.mode = Mode::Normal;
    editor.editing.insert_session.insert_keys.replaced = None;
    editor.editing.insert_session.insert_keys.origin = None;
    editor.apply_pending_diagnostics();
    editor.set_head(editor.head().saturating_sub(1));
    let extras: Vec<strop_core::selection::Selection> = editor
        .extra_selections()
        .iter()
        .map(|s| s.with_head(s.head.saturating_sub(1)))
        .collect();
    editor.sels_mut().set_extra_selections(extras);
    if let Some(rec) = editor.editing.insert_session.recording_insert.take() {
        if editor.editing.insert_session.block_insert_state.is_some() {
            editor.block_replicate(&rec);
        }
        editor.editing.repeat.dot.insert = Some(rec);
    } else {
        editor.editing.insert_session.insert_open = None;
    }
    editor.clamp_cursor();
    editor.merge_cursors();
    // the insert session is one undo unit
    if let Some(step) = editor.editing.insert_session.insert_keys.step.take() {
        editor.close_step(step);
    }
}

fn replay_count(editor: &mut Editor, count: usize) {
    let keys = editor
        .editing
        .insert_session
        .insert_replay
        .clone()
        .unwrap_or_default();
    let open = editor.editing.insert_session.insert_open.is_some();
    for _ in 1..count {
        if open {
            editor.replay_insert_key(Key::Enter);
        }
        for step in &keys {
            editor.replay_insert_step(step.clone());
        }
    }
    editor.replay_insert_key(Key::Esc);
}

/// Every cursor once, in position order: stacked cursors edit once.
fn distinct_cursors(editor: &Editor) -> Vec<usize> {
    let mut positions = editor.all_cursors();
    positions.sort_unstable();
    positions.dedup();
    positions
}

fn removal(cursor: usize, start: usize, end: usize) -> Edit {
    Edit {
        cursor: ByteOffset::new(cursor),
        start: ByteOffset::new(start),
        end: ByteOffset::new(end),
        text: String::new(),
        landing: 0,
    }
}

/// Backspace: every cursor deletes one character back, bottom-up so
/// positions never shift mid-batch (0013 §3).
pub(crate) fn delete_backward(editor: &mut Editor) {
    let mut positions = distinct_cursors(editor);
    positions.retain(|&p| p > 0); // cursors at 0 can't delete
    let edits: Vec<_> = positions
        .iter()
        .map(|&pos| {
            let start = if editor.buf().byte_at(pos - 1) == Some(b'\n')
                && pos > 1
                && editor.buf().byte_at(pos - 2) == Some(b'\r')
            {
                pos - 2
            } else {
                editor.buf().clamp_boundary(pos - 1)
            };
            removal(pos, start, pos)
        })
        .collect();
    let removed_chars = edits
        .iter()
        .find(|edit| edit.cursor.get() == editor.head())
        .map_or(0, |edit| {
            editor
                .buf()
                .text()
                .byte_slice(edit.start.get()..edit.end.get())
                .len_chars()
        });
    if edits.is_empty() {
        return;
    }
    editor.apply_indentation(&edits);
    if let Some(rec) = &mut editor.editing.insert_session.recording_insert {
        for _ in 0..removed_chars {
            rec.pop();
        }
    }
}

/// Vim's `<Del>`: the character under each cursor (at a line's end, the
/// line break: the next line joins).
pub(crate) fn delete_forward(editor: &mut Editor) {
    let positions = distinct_cursors(editor);
    let len = editor.buf().len_bytes();
    let edits: Vec<_> = positions
        .iter()
        .filter(|&&pos| pos < len)
        .map(|&pos| {
            let end = if editor.buf().byte_at(pos) == Some(b'\r')
                && editor.buf().byte_at(pos + 1) == Some(b'\n')
            {
                pos + 2
            } else {
                editor.buf().ceil_boundary(pos + 1)
            };
            removal(pos, pos, end)
        })
        .collect();
    if !edits.is_empty() {
        editor.apply_indentation(&edits);
    }
}

/// Home, End and the arrows move in insert too (vim), char-boundary honest.
/// A moved caret starts a new insert where it lands (vim's `start_arrow`):
/// the next key records a fresh origin.
pub(crate) fn move_caret(editor: &mut Editor, key: Key) {
    editor.editing.insert_session.insert_keys.origin = None;
    let line = editor.buf().line_of(editor.head());
    let start = editor.buf().line_start(line);
    let end = editor.buf().line_end(line);
    match key {
        Key::Home => editor.set_head(start),
        Key::End => editor.set_head(end),
        Key::Left if editor.head() > start => {
            editor.set_head(editor.buf().clamp_boundary(editor.head() - 1));
        }
        Key::Right if editor.head() < end => {
            editor.set_head(editor.buf().ceil_boundary(editor.head() + 1));
        }
        Key::Up | Key::Down => {
            let target = if key == Key::Up {
                line.saturating_sub(1)
            } else {
                (line + 1).min(editor.buf().len_lines().saturating_sub(1))
            };
            let col = editor
                .buf()
                .col_of(editor.head())
                .min(editor.buf().line_end(target) - editor.buf().line_start(target));
            editor.set_head(
                editor
                    .buf()
                    .clamp_boundary(editor.buf().line_start(target) + col),
            );
        }
        _ => {}
    }
}

/// Typed text at every cursor, recorded for dot-repeat.
pub(crate) fn type_text(editor: &mut Editor, text: &str) {
    let positions = distinct_cursors(editor);
    editor.mirror_insert(&positions, text);
    if let Some(rec) = &mut editor.editing.insert_session.recording_insert {
        rec.push_str(text);
    }
}
