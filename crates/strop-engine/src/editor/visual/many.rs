//! Visual verbs over several selections (many-selections RFC §3): each
//! acts at every selection as one undo step, and selections whose targets
//! meet act once (`selecting::each_merged`). Visual block keeps its one
//! rectangle; one selection takes the verbs' own paths in `verbs.rs`.

use std::collections::BTreeMap;

use crate::editor::transact::EditIntent;
use strop_core::selection::Selection;
use strop_core::{Range, Replacement};

use super::verbs::{lines_of, put_text};
use crate::editor::registers::RegisterShape;
use crate::editor::selecting::{self, merge_targets};
use crate::editor::{Editor, Mode, Register};

/// Several selections in charwise or line Visual.
pub(super) fn several(editor: &Editor) -> bool {
    editor.sels().count() > 1 && matches!(editor.world.mode, Mode::Visual | Mode::VisualLine)
}

/// Every selection, the primary first.
fn selections(editor: &Editor) -> Vec<Selection> {
    std::iter::once(editor.sels().primary())
        .chain(editor.extra_selections().iter().copied())
        .collect()
}

/// Each selection's range in this Visual mode (whole lines when
/// `whole_lines`), paired with its head.
fn ranges(editor: &Editor, whole_lines: bool) -> Vec<((usize, usize), usize)> {
    selections(editor)
        .into_iter()
        .filter_map(|selection| {
            let range = if whole_lines {
                Some(editor.line_range_of(selection))
            } else {
                editor.visual_range_of(selection)
            }?;
            Some(((range.start.get(), range.end.get()), selection.head))
        })
        .collect()
}

/// `p` / `P` over every selection: each takes the register's place, its
/// own piece when the register holds one per selection (kernel `piece`).
/// The replaced texts become the unnamed register, one piece each, unless
/// `keep`.
pub(super) fn put(editor: &mut Editor, name: Option<char>, count: usize, keep: bool) -> bool {
    let register = editor.register(name);
    if matches!(register.shape, RegisterShape::Blockwise { .. }) {
        editor.world.message = "put over a selection: block text is not supported".into();
        return false;
    }
    let linewise = editor.world.mode == Mode::VisualLine;
    let merged = merge_targets(ranges(editor, linewise), editor.head());
    let replaced: Vec<String> = merged
        .targets
        .iter()
        .map(|&(start, end)| editor.buf().slice_string(Range::charwise(start, end)))
        .collect();
    let newline = editor.newline_str().to_owned();
    let register_lines = register.shape == RegisterShape::Linewise;
    let pieces = merged.targets.len();
    editor.world.mode = Mode::Normal;
    selecting::each_target(editor, &merged, |editor, k, (start, end)| {
        let body = match strop_kernel::selections::piece(register.pieces.len(), pieces, k) {
            Some(piece) if register_lines => {
                Register::linewise(register.pieces[piece].as_str()).text
            }
            Some(piece) => register.pieces[piece].clone(),
            None => register.text.clone(),
        }
        .repeat(count);
        let (text, land) = put_text(&newline, body, linewise, register_lines);
        editor.apply_placed(
            vec![Replacement::new(Range::charwise(start, end), text)],
            EditIntent::Plain,
        );
        super::verbs::land_put(editor, start + land, linewise || register_lines);
    });
    if !keep {
        let text = replaced.join("\n");
        let register = if linewise {
            Register::linewise(text)
        } else {
            Register::characterwise(text)
        };
        editor.delete_register(None, register.with_pieces(replaced), false);
    }
    true
}

/// `J` / `gJ` on every selection's lines (at least two each).
pub(super) fn join(editor: &mut Editor, spaces: bool) {
    let last_line = editor.buf().last_content_line();
    let targets = selections(editor)
        .into_iter()
        .map(|selection| {
            let (first, last) = lines_of(editor, selection);
            let last = last.max(first + 1).min(last_line);
            let start = editor.buf().line_start(first);
            ((start, editor.buf().line_end(last)), selection.head)
        })
        .collect();
    editor.world.mode = Mode::Normal;
    let primary = editor.head();
    selecting::each_merged(editor, targets, primary, |editor, _, (start, end)| {
        let lines = editor.buf().line_of(end) - editor.buf().line_of(start) + 1;
        editor.set_head(start);
        crate::editor::normal::edits::join_lines(editor, Some(lines), spaces);
    });
}

/// `r<c>`: every character of every selection becomes `c`; line breaks stay.
pub(super) fn replace(editor: &mut Editor, c: char) {
    let targets = ranges(editor, false);
    editor.world.mode = Mode::Normal;
    let primary = editor.head();
    selecting::each_merged(editor, targets, primary, |editor, _, (start, end)| {
        let range = Range::charwise(start, end);
        let text = editor.buf().slice_string(range);
        let replaced: String = text
            .chars()
            .map(|old| if matches!(old, '\n' | '\r') { old } else { c })
            .collect();
        if replaced != text {
            editor.apply_placed(vec![Replacement::new(range, replaced)], EditIntent::Plain);
        }
        editor.set_head(start);
        editor.clamp_cursor();
    });
}

/// `I` / `A` at every selection: before its first character or after its
/// last (column 1 of its first or last line in line Visual), then one
/// Insert at all of them.
pub(super) fn insert(editor: &mut Editor, append: bool) {
    let linewise = editor.world.mode == Mode::VisualLine;
    let spot = |editor: &Editor, selection: Selection| {
        let (first, last) = lines_of(editor, selection);
        match (linewise, append) {
            (true, false) => editor.buf().line_start(first),
            (true, true) => editor.buf().line_start(last),
            (false, _) => {
                let range = editor.visual_range_of(selection);
                let (start, end) = range.map_or((selection.head, selection.head), |range| {
                    (range.start.get(), range.end.get())
                });
                if append {
                    let line = editor.buf().line_of(selection.anchor.max(selection.head));
                    end.min(editor.buf().line_end(line))
                } else {
                    start
                }
            }
        }
    };
    let primary = spot(editor, editor.sels().primary());
    let extras: Vec<usize> = editor
        .extra_selections()
        .iter()
        .map(|selection| spot(editor, *selection))
        .collect();
    editor.world.mode = Mode::Normal;
    editor.sels_mut().collapse_primary(primary);
    editor.sels_mut().set_extras(extras);
    editor.enter_insert_from("i", None);
}

/// `o` / `O`: every selection's cursor goes to its other end.
pub(super) fn swap_ends(editor: &mut Editor) {
    let primary = editor.sels().primary();
    editor
        .sels_mut()
        .stretch_primary(primary.head, primary.anchor);
    let extras: Vec<Selection> = editor
        .extra_selections()
        .iter()
        .map(|selection| Selection {
            anchor: selection.head,
            head: selection.anchor,
        })
        .collect();
    editor.sels_mut().set_extra_selections(extras);
}

/// Each selection's lines, paired with its head, and per head where its
/// edit starts and which lines it spans: a run finds its selection by the
/// cursor that acts for it.
type Spans = (
    Vec<((usize, usize), usize)>,
    BTreeMap<usize, (usize, usize, usize)>,
);

/// Each selection's whole lines as a target (`end` past the last line when
/// `past`, else at its end), and where in them the verb starts.
fn line_spans(editor: &Editor, past: bool) -> Spans {
    let mut targets = Vec::new();
    let mut spans = BTreeMap::new();
    for selection in selections(editor) {
        let (first, last) = lines_of(editor, selection);
        let start = editor.buf().line_start(first);
        let end = if past {
            editor.line_range_of(selection).end.get()
        } else {
            editor.buf().line_end(last)
        };
        let from = match editor.world.mode {
            Mode::Visual => selection.anchor.min(selection.head),
            _ => start,
        };
        targets.push(((start, end), selection.head));
        spans.insert(selection.head, (from, first, last));
    }
    (targets, spans)
}

/// `Ctrl-A` / `Ctrl-X`: add to the first number on each line of every
/// selection.
pub(super) fn add(editor: &mut Editor, delta: i64) {
    let (targets, spans) = line_spans(editor, false);
    editor.world.mode = Mode::Normal;
    let primary = editor.head();
    selecting::each_merged(editor, targets, primary, |editor, _, _| {
        let Some(&(from, first, last)) = spans.get(&editor.head()) else {
            return;
        };
        super::verbs::add_on_lines(editor, from, first, last, delta);
        editor.set_head(from);
        editor.clamp_cursor();
    });
}

/// `Ctrl-C` / `gc`: toggle comments on every selection's lines; each
/// cursor keeps its line and column.
pub(super) fn comment(editor: &mut Editor) {
    let (targets, spans) = line_spans(editor, true);
    editor.world.mode = Mode::Normal;
    // each cursor keeps its column on its selection's first line
    let column = |editor: &Editor, head: usize| editor.buf().col_of(head);
    let columns: BTreeMap<usize, usize> = spans
        .keys()
        .map(|&head| (head, column(editor, head)))
        .collect();
    let primary = editor.head();
    selecting::each_merged(editor, targets, primary, |editor, _, (start, end)| {
        let head = editor.head();
        let column = columns.get(&head).copied().unwrap_or(0);
        editor.set_head(start + column);
        editor.clamp_cursor();
        editor.toggle_comments(Range::linewise(start, end));
    });
}
