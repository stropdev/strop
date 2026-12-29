//! Visual-mode verbs (0095 §2.3): what each key of the `visual` section
//! does with the selection. Operators run through the one operator
//! engine (`normal/operators.rs`); the rest are here.

use crate::editor::transact::EditIntent;
use strop_core::selection::Selection;
use strop_core::{Range, Replacement};
use strop_grammar::{self as grammar, Op};

use super::repeat::VisualRepeat;
use crate::editor::normal::operators::{Operand, Operation};
use crate::editor::registers::RegisterShape;
use crate::editor::{Editor, LastSearch, Mode, Register};
use crate::keymap::VisualVerb;
use crate::reducers::editing::repeat::Change;

pub(crate) fn visual_verb(
    editor: &mut Editor,
    verb: VisualVerb,
    count: Option<usize>,
    register: Option<char>,
    arg: char,
) {
    let repeat = VisualRepeat::capture(editor, verb, count, register, arg);
    perform(editor, verb, count, register, arg, repeat);
}

/// `.` after a Visual verb: the verb again, on the selection the replay
/// built, keeping the repeat it came from.
pub(super) fn run_verb(editor: &mut Editor, repeat: VisualRepeat) {
    perform(
        editor,
        repeat.verb,
        repeat.count,
        repeat.register,
        repeat.arg,
        Some(repeat),
    );
}

/// Run a verb on the selection; once it has applied, `repeat` is what
/// `.` does next — recorded here, so no verb can forget it.
fn perform(
    editor: &mut Editor,
    verb: VisualVerb,
    count: Option<usize>,
    register: Option<char>,
    arg: char,
    repeat: Option<VisualRepeat>,
) {
    let reads_only = matches!(
        verb,
        VisualVerb::Operator(Op::Yank)
            | VisualVerb::Lines(Op::Yank)
            | VisualVerb::SwapEnds
            | VisualVerb::Search { .. }
            | VisualVerb::SyntaxGrow
            | VisualVerb::SyntaxShrink
    );
    if editor.buf().readonly && !reads_only {
        editor.refuse_readonly();
        editor.world.mode = Mode::Normal;
        return;
    }
    let writes_register = matches!(verb, VisualVerb::Operator(_) | VisualVerb::Lines(_));
    if writes_register && !editor.register_writable(register) {
        return;
    }
    // several selections: every verb acts at each (many-selections RFC §3)
    let many = super::many::several(editor);
    let applied = match verb {
        VisualVerb::Operator(op) => {
            visual_operate(editor, op, register, false, count.unwrap_or(1));
            true
        }
        VisualVerb::Lines(op) => {
            visual_operate(editor, op, register, true, count.unwrap_or(1));
            true
        }
        VisualVerb::Put { keep } if many => {
            super::many::put(editor, register, count.unwrap_or(1), keep)
        }
        VisualVerb::Put { keep } => visual_put(editor, register, count.unwrap_or(1), keep),
        VisualVerb::Join { spaces } if many => {
            super::many::join(editor, spaces);
            true
        }
        VisualVerb::Join { spaces } => {
            let (first, last) = selected_lines(editor);
            editor.world.mode = Mode::Normal;
            editor.set_head(editor.buf().line_start(first));
            crate::editor::normal::edits::join_lines(editor, Some(last - first + 1), spaces);
            true
        }
        VisualVerb::Replace if many => {
            super::many::replace(editor, arg);
            true
        }
        VisualVerb::Replace => {
            visual_replace(editor, arg);
            true
        }
        VisualVerb::Surround => crate::editor::normal::surround::visual_surround(editor, arg),
        VisualVerb::Insert { append } if many => {
            super::many::insert(editor, append);
            true
        }
        VisualVerb::Insert { append } => {
            visual_insert(editor, append);
            true
        }
        VisualVerb::SwapEnds => {
            super::many::swap_ends(editor);
            true
        }
        VisualVerb::Search { backward } => {
            visual_search(editor, backward);
            true
        }
        VisualVerb::Comment => {
            editor.toggle_visual_comments();
            true
        }
        VisualVerb::Add { negative } => {
            visual_add_step(editor, count.unwrap_or(1), negative, many);
            true
        }
        VisualVerb::SyntaxGrow => {
            super::syntax_select::grow(editor);
            false
        }
        VisualVerb::SyntaxShrink => {
            super::syntax_select::shrink(editor);
            false
        }
    };
    if let (true, Some(repeat)) = (applied, repeat) {
        editor.editing.repeat.dot.record(Change::Visual(repeat));
    }
}

fn visual_add_step(editor: &mut Editor, count: usize, negative: bool, many: bool) {
    let amount = count as i64;
    let delta = if negative { -amount } else { amount };
    if many {
        super::many::add(editor, delta);
    } else {
        visual_add(editor, delta);
    }
}

/// The selection's first and last line.
pub(crate) fn selected_lines(editor: &Editor) -> (usize, usize) {
    lines_of(editor, editor.sels().primary())
}

/// One selection's first and last line.
pub(crate) fn lines_of(editor: &Editor, selection: Selection) -> (usize, usize) {
    strop_kernel::lines::span(
        editor.buf().line_of(selection.anchor),
        editor.buf().line_of(selection.head),
    )
}

/// The ranges an operator covers: the selection, one range per row of a
/// block, or one per selection (many-selections RFC §3): the lines of
/// selections that share lines are one range.
fn selected_ranges(editor: &Editor, whole_lines: bool) -> Vec<Range> {
    let lines = whole_lines || editor.world.mode == Mode::VisualLine;
    if lines && editor.sels().count() == 1 {
        return vec![editor.selected_line_range()];
    }
    if lines {
        let mut spans: Vec<(usize, usize)> = std::iter::once(editor.sels().primary())
            .chain(editor.extra_selections().iter().copied())
            .map(|selection| {
                let range = editor.line_range_of(selection);
                (range.start.get(), range.end.get())
            })
            .collect();
        spans.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
        for (start, end) in spans {
            match merged.last_mut() {
                Some(last) if start < last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        return merged
            .into_iter()
            .map(|(start, end)| Range::linewise(start, end))
            .collect();
    }
    if editor.world.mode == Mode::VisualBlock {
        return editor.block_row_ranges();
    }
    if editor.sels().count() == 1 {
        return editor.visual_range().into_iter().collect();
    }
    let mut spans: Vec<(usize, usize)> = std::iter::once(editor.sels().primary())
        .chain(editor.extra_selections().iter().copied())
        .map(|selection| editor.selection_span(selection))
        .collect();
    spans.sort_unstable();
    spans.dedup();
    spans
        .into_iter()
        .map(|(start, end)| Range::charwise(start, end).with_inclusive(true))
        .collect()
}

/// An operator over the selection, through the one operator engine.
fn visual_operate(
    editor: &mut Editor,
    op: Op,
    register: Option<char>,
    whole_lines: bool,
    count: usize,
) {
    if op == Op::Comment {
        editor.toggle_visual_comments();
        return;
    }
    if op == Op::Filter {
        let (first, _) = selected_lines(editor);
        editor.world.mode = Mode::Normal;
        editor.sels_mut().collapse_extras();
        editor.set_head(editor.buf().line_start(first));
        editor.open_ex_line("'<,'>!");
        return;
    }
    let block = editor.world.mode == Mode::VisualBlock && !whole_lines;
    if block && matches!(op, Op::Delete | Op::Yank | Op::Change) {
        // a block has its own register shape and its own Insert
        match op {
            Op::Yank => editor.block_yank(register),
            Op::Change => editor.block_change(register),
            _ => editor.block_delete(register),
        }
        return;
    }
    let occurrences = editor.world.mode == Mode::Visual && editor.sels().count() > 1;
    if occurrences && matches!(op, Op::Delete | Op::Yank | Op::Change) {
        // occurrence selections (0049 §7.4) keep their own cursors
        editor.visual_operate_cascade(op, register);
        return;
    }
    let ranges = selected_ranges(editor, whole_lines);
    let Some(first) = ranges.first().copied() else {
        editor.world.mode = Mode::Normal;
        return;
    };
    let head = editor.head();
    // with several selections the range that holds the primary carries
    // its cursor; a block's rows are one selection, led by its first row
    let several = editor.sels().count() > 1;
    let primary = if several {
        ranges
            .iter()
            .position(|range| {
                range.start.get() <= head && head < range.end.get().max(range.start.get() + 1)
            })
            .unwrap_or(0)
    } else {
        0
    };
    let operands: Vec<Operand> = ranges
        .iter()
        .enumerate()
        .map(|(index, range)| Operand {
            cursor: if index == primary {
                head
            } else {
                range.start.get()
            },
            range: *range,
            origin: range.start.get(),
            end_adjusted: false,
        })
        .collect();
    let column = crate::editor::normal::operators::kept_column(editor, op, &operands[primary]);
    let linewise = first.is_linewise();
    editor.world.mode = Mode::Normal;
    editor.sels_mut().collapse_extras();
    // several ranges: each cursor lands on its own (many-selections RFC §3)
    let lines: Vec<usize> = operands
        .iter()
        .map(|operand| editor.buf().line_of(operand.range.start))
        .collect();
    crate::editor::normal::operators::apply_operator(
        editor,
        Operation {
            op,
            register,
            shift_levels: count,
            operands: &operands,
            reg_one: false,
            keys: if linewise { "V..." } else { "v..." },
            column,
        },
    );
    if several && matches!(op, Op::Yank | Op::Indent | Op::Dedent) {
        land_on_lines(editor, op, &operands, &lines, primary);
    }
}

/// After a yank or a shift over several ranges: each cursor at its range's
/// start (a yank) or its first line's first non-blank (a shift).
fn land_on_lines(
    editor: &mut Editor,
    op: Op,
    operands: &[Operand],
    lines: &[usize],
    primary: usize,
) {
    let spots: Vec<usize> = operands
        .iter()
        .zip(lines)
        .map(|(operand, &line)| {
            if op == Op::Yank {
                return operand.origin;
            }
            let (start, end) = (editor.buf().line_start(line), editor.buf().line_end(line));
            (start..end)
                .find(|at| !matches!(editor.buf().byte(*at), b' ' | b'\t'))
                .unwrap_or(end)
        })
        .collect();
    editor.set_head(spots[primary]);
    editor.clamp_cursor();
    let extras: Vec<usize> = spots
        .iter()
        .enumerate()
        .filter(|&(k, _)| k != primary)
        .map(|(_, &at)| editor.clamp_pos(at))
        .collect();
    editor.sels_mut().set_extras(extras);
}

/// `p` / `P`: the register takes the selection's place. The replaced
/// text becomes the unnamed register unless `keep`. False when it
/// refused.
fn visual_put(editor: &mut Editor, name: Option<char>, count: usize, keep: bool) -> bool {
    let register = editor.register(name);
    if matches!(register.shape, RegisterShape::Blockwise { .. })
        || editor.world.mode == Mode::VisualBlock
    {
        editor.world.message = "put over a selection: block text is not supported".into();
        return false;
    }
    let linewise = editor.world.mode == Mode::VisualLine;
    let Some(range) = editor.visual_range() else {
        return false;
    };
    let replaced = editor.buf().slice_string(range);
    let newline = editor.newline_str();
    let body = register.text.repeat(count);
    let register_lines = register.shape == RegisterShape::Linewise;
    let (text, land) = put_text(newline, body, linewise, register_lines);
    editor.step(editor.current(), |editor, _step| {
        editor.apply_placed(
            vec![Replacement::new(range, text.clone())],
            EditIntent::Plain,
        );
    });
    if !keep {
        let replaced = if linewise {
            Register::linewise(replaced)
        } else {
            Register::characterwise(replaced)
        };
        editor.delete_register(None, replaced, false);
    }
    editor.world.mode = Mode::Normal;
    land_put(editor, range.start.get() + land, linewise || register_lines);
    editor.flash(Range::charwise(editor.head(), editor.head()));
    true
}

/// The text a put over a selection inserts, and where in it the cursor
/// lands: lines put over characters go on lines of their own.
pub(super) fn put_text(
    newline: &str,
    body: String,
    linewise: bool,
    register_lines: bool,
) -> (String, usize) {
    match (linewise, register_lines) {
        (true, true) => (body, 0),
        (true, false) => (format!("{body}{newline}"), 0),
        (false, true) => (format!("{newline}{body}"), newline.len()),
        (false, false) => {
            let last = body.chars().next_back().map_or(0, char::len_utf8);
            let land = body.len().saturating_sub(last);
            (body, land)
        }
    }
}

/// The cursor after a put over a selection: at `at`, or on the first
/// non-blank of its line when lines were put.
pub(super) fn land_put(editor: &mut Editor, at: usize, lines: bool) {
    if lines {
        let end = editor.buf().line_end(editor.buf().line_of(at));
        let text = (at..end)
            .find(|at| !matches!(editor.buf().byte(*at), b' ' | b'\t'))
            .unwrap_or(at);
        editor.set_head(text);
    } else {
        editor.set_head(at);
    }
    editor.clamp_cursor();
}

/// `r<c>`: every selected character becomes `c`; line breaks stay.
fn visual_replace(editor: &mut Editor, c: char) {
    let ranges = selected_ranges(editor, false);
    let Some(first) = ranges.first().copied() else {
        return;
    };
    editor.step(editor.current(), |editor, _step| {
        for range in ranges.iter().rev() {
            let text = editor.buf().slice_string(*range);
            let replaced: String = text
                .chars()
                .map(|old| if matches!(old, '\n' | '\r') { old } else { c })
                .collect();
            editor.apply_placed(vec![Replacement::new(*range, replaced)], EditIntent::Plain);
        }
    });
    editor.world.mode = Mode::Normal;
    editor.sels_mut().collapse_extras();
    editor.set_head(first.start.get());
    editor.clamp_cursor();
    editor.flash(Range::charwise(editor.head(), editor.head()));
}

/// `I` / `A`. A block inserts on every row: at its left edge, or
/// after its right edge (after each line's end when it was extended
/// with `$`). Any other selection inserts once, where Vim does: `I` in
/// column 1 of the first line; `A` after the selection's last
/// character, or in column 1 of the last line of a linewise one.
fn visual_insert(editor: &mut Editor, append: bool) {
    if editor.world.mode == Mode::VisualBlock {
        editor.block_insert(append);
        return;
    }
    let (first, last) = selected_lines(editor);
    let linewise = editor.world.mode == Mode::VisualLine;
    let after = editor.visual_range().map(|range| range.end.get());
    editor.world.mode = Mode::Normal;
    editor.sels_mut().collapse_extras();
    let at = match (append, linewise, after) {
        (true, false, Some(after)) => {
            let line = editor.buf().line_of(editor.anchor().max(editor.head()));
            after.min(editor.buf().line_end(line))
        }
        (true, ..) => editor.buf().line_start(last),
        (false, ..) => editor.buf().line_start(first),
    };
    editor.set_head(at);
    editor.enter_insert_from("i", None);
}

/// `*` / `#`: search for the selected text, literally.
fn visual_search(editor: &mut Editor, backward: bool) {
    let Some(range) = editor.visual_range() else {
        return;
    };
    let text = editor.buf().slice_string(range);
    let text = text.trim_end_matches(['\n', '\r']);
    let mut pattern = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => pattern.push_str("\\n"),
            '\\' | '/' | '.' | '*' | '[' | ']' | '~' | '^' | '$' => {
                pattern.push('\\');
                pattern.push(c);
            }
            other => pattern.push(other),
        }
    }
    let query = match grammar::CompiledQuery::compile(&pattern, false) {
        Ok(query) => query,
        Err(error) => {
            editor.world.message = error.to_string();
            return;
        }
    };
    editor.world.mode = Mode::Normal;
    editor.set_head(range.start.get());
    editor.editing.repeat.last_search = Some(LastSearch { query, backward });
    editor.repeat_search(false);
}

/// `Ctrl-A` / `Ctrl-X`: add to the first number on each selected line.
fn visual_add(editor: &mut Editor, delta: i64) {
    let Some(range) = editor
        .visual_range()
        .or_else(|| (editor.world.mode == Mode::VisualBlock).then(|| editor.selected_line_range()))
    else {
        return;
    };
    let (first, last) = selected_lines(editor);
    let from = if editor.world.mode == Mode::Visual {
        range.start.get()
    } else {
        editor.buf().line_start(first)
    };
    editor.world.mode = Mode::Normal;
    editor.step(editor.current(), |editor, _step| {
        add_on_lines(editor, from, first, last, delta);
    });
    editor.set_head(from);
    editor.clamp_cursor();
}

/// Add `delta` to the first number on each of lines `first..=last`, on the
/// first from `from`.
pub(super) fn add_on_lines(
    editor: &mut Editor,
    from: usize,
    first: usize,
    last: usize,
    delta: i64,
) {
    for line in (first..=last).rev() {
        let start = if line == first {
            from
        } else {
            editor.buf().line_start(line)
        };
        if let Some((range, replacement)) =
            crate::editor::normal::edits::number_edit(editor, start, delta)
        {
            editor.apply_placed(
                vec![Replacement::new(range, replacement)],
                EditIntent::Plain,
            );
        }
    }
}
