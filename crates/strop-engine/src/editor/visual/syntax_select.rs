//! Visual syntax-node expansion (`an` / `Alt-o`) and shrinking (`in` / `Alt-i`)
//! across single or multiple selections (#351).

use strop_core::selection::Selection;
use strop_syntax::textobjects;

use crate::editor::{Editor, Mode};

fn current_selections(editor: &Editor) -> Vec<Selection> {
    let mut all = Vec::with_capacity(1 + editor.extra_selections().len());
    all.push(editor.sels().primary());
    all.extend(editor.extra_selections().iter().copied());
    all
}

fn apply_selections(editor: &mut Editor, selections: &[Selection]) {
    let Some((&primary, extras)) = selections.split_first() else {
        return;
    };
    editor.view_mut().desired_column = None;
    editor
        .sels_mut()
        .stretch_primary(primary.anchor, primary.head);
    editor
        .sels_mut()
        .set_extra_selections(extras.iter().copied());
    editor.world.mode = Mode::Visual;
}

/// Convert an exclusive byte range `(start, end)` into an inclusive Visual
/// `Selection` (`anchor = start`, `head = last char start before end`).
fn span_to_selection(editor: &Editor, start: usize, end: usize) -> Option<Selection> {
    if start >= end {
        return None;
    }
    let head = editor.buf().clamp_boundary(end.saturating_sub(1));
    Some(Selection {
        anchor: start,
        head,
    })
}

/// Grow every active Visual selection to the smallest strictly enclosing named
/// AST node, pushing the prior selection set onto `syntax_expand_stack`.
pub(super) fn grow(editor: &mut Editor) {
    let before = current_selections(editor);
    let mut next = Vec::with_capacity(before.len());
    let mut grew = false;
    {
        let Some(tree) = editor.syntax_tree(editor.current()) else {
            editor.world.message = "no syntax tree for this buffer".into();
            return;
        };
        for &sel in &before {
            let range = editor.visual_range_of(sel);
            let (start, end) = match range {
                Some(r) => (r.start.get(), r.end.get()),
                None => (sel.anchor.min(sel.head), sel.anchor.max(sel.head)),
            };
            if let Some((ns, ne)) = textobjects::expand_node(tree, start, end) {
                if let Some(updated) = span_to_selection(editor, ns, ne) {
                    if updated != sel {
                        grew = true;
                    }
                    next.push(updated);
                    continue;
                }
            }
            next.push(sel);
        }
    }
    if grew {
        editor.editing.places.syntax_expand_stack.push(before);
        apply_selections(editor, &next);
    }
}

/// Shrink every active Visual selection by popping the last expansion snapshot,
/// or falling back to the first strictly smaller named AST child when the
/// stack is empty.
pub(super) fn shrink(editor: &mut Editor) {
    if let Some(previous) = editor.editing.places.syntax_expand_stack.pop() {
        apply_selections(editor, &previous);
        return;
    }
    let before = current_selections(editor);
    let mut next = Vec::with_capacity(before.len());
    let mut shrunk = false;
    {
        let Some(tree) = editor.syntax_tree(editor.current()) else {
            editor.world.message = "no syntax tree for this buffer".into();
            return;
        };
        for &sel in &before {
            let range = editor.visual_range_of(sel);
            let (start, end) = match range {
                Some(r) => (r.start.get(), r.end.get()),
                None => (sel.anchor.min(sel.head), sel.anchor.max(sel.head)),
            };
            if let Some((ns, ne)) = textobjects::shrink_node(tree, start, end) {
                if let Some(updated) = span_to_selection(editor, ns, ne) {
                    if updated != sel {
                        shrunk = true;
                    }
                    next.push(updated);
                    continue;
                }
            }
            next.push(sel);
        }
    }
    if shrunk {
        apply_selections(editor, &next);
    }
}
