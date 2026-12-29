//! Completion on the command line (plan 0110 §3.2). The line is split
//! once at the cursor (`split`): a command name lists commands, ranked
//! so the top row is what `Enter` would run (`rank`); an argument lists
//! what its command declares — files and directories (`paths`, a worker
//! job), buffers, words, themes, help topics (`arguments`).
//!
//! The menu opens by itself while a command name is typed and on `Tab`
//! or `Ctrl-D` anywhere; nothing is selected until `Tab`. `Tab` writes
//! the selected row into the line and, past the last row, puts back what
//! was typed. Everything here runs when the line changes; the renderer
//! only reads [`Completion`].

mod arguments;
pub(crate) mod paths;
mod rank;
pub(crate) mod split;
#[cfg(test)]
mod tests;

use super::table::Arg;
use crate::editor::Editor;
pub(crate) use crate::reducers::editing::ex::{Completion, Row};
pub(crate) use crate::reducers::editing::ex::{Step, Text};
use crate::view::MenuKind;
use split::Target;

/// After every edit of a `:` line: the menu follows what is typed.
pub(crate) fn typed(editor: &mut Editor) {
    refresh(editor, false);
}

/// A row is selected: `Up`/`Down` move in the menu, not in history.
pub(crate) fn selected(editor: &Editor) -> bool {
    editor.cmdline.completion.is_open() && editor.cmdline.completion.selected.is_some()
}

/// One `Tab`-family key. False when it does nothing here (`Ctrl-E`
/// with nothing selected is End; `Ctrl-Y` with nothing selected).
pub(crate) fn step(editor: &mut Editor, step: Step) -> bool {
    if editor.cmdline.sigil() != Some(':') {
        return false;
    }
    let completion = &mut editor.cmdline.completion;
    match step {
        Step::Accept | Step::Dismiss if completion.selected.is_none() => return false,
        Step::Accept => {
            completion.close();
            return true;
        }
        Step::Dismiss => {
            apply(editor, None);
            editor.cmdline.completion.close();
            return true;
        }
        Step::List => {
            editor.cmdline.completion.select_on_arrival = false;
            refresh(editor, true);
            return true;
        }
        Step::Next | Step::Previous => {}
    }
    if !completion.is_open() {
        completion.select_on_arrival = true;
        refresh(editor, true);
        if !editor.cmdline.completion.is_open() {
            return true; // nothing to list, or a listing is on its way
        }
    }
    let completion = &editor.cmdline.completion;
    let last = completion.rows.len() - 1;
    let next = match (completion.selected, step == Step::Next) {
        (None, true) => Some(0),
        (None, false) => Some(last),
        (Some(at), true) => (at < last).then_some(at + 1),
        (Some(at), false) => at.checked_sub(1),
    };
    apply(editor, next);
    // one match completes the word; the next Tab starts afresh (a
    // directory descends)
    if editor.cmdline.completion.rows.len() == 1 && next.is_some() {
        editor.cmdline.completion.close();
    }
    true
}

/// Write row `selected` (or what was typed) into the line.
fn apply(editor: &mut Editor, selected: Option<usize>) {
    let (line, completion) = editor.cmdline.parts_mut();
    let Some(line) = line else {
        return;
    };
    let (start, end) = completion.span;
    let text = match selected {
        Some(at) => completion.rows[at].text.as_str(),
        None => completion.typed.as_str(),
    };
    line.replace_body(start, end, text);
    completion.span.1 = start + text.len();
    completion.selected = selected;
    editor.cmdline_parse();
}

/// Recompute the menu from the line. `explicit` is `Tab`/`Ctrl-D`:
/// it opens a menu that typing alone does not (arguments, an empty
/// name) and fetches a path listing.
fn refresh(editor: &mut Editor, explicit: bool) {
    let Some(line) = editor.cmdline.line().filter(|line| line.sigil() == ':') else {
        return;
    };
    let target = split::target(line.body(), line.cursor() - 1);
    let usage = split::command(line.body()).map(|command| command.usage);
    editor.cmdline.completion.usage = usage;
    let was_open = editor.cmdline.completion.open;
    let kind = editor.cmdline.completion.kind;
    match target {
        Target::None => editor.cmdline.completion.close(),
        Target::Name { start, end } => {
            let (line, completion) = editor.cmdline.parts_mut();
            let Some(line) = line else { return };
            let body = line.body();
            let word = &body[start..end];
            if word.is_empty() && !explicit && !was_open {
                completion.close();
                return;
            }
            rank::commands(word, &mut completion.rows, &mut completion.scratch);
            completion.show(
                MenuKind::Commands,
                Text::Static("commands"),
                body,
                start,
                end,
            );
        }
        Target::Arg {
            command,
            arg,
            start,
            end,
        } => {
            let menu = match arg {
                Arg::File | Arg::Directory => MenuKind::Paths,
                Arg::Buffer => MenuKind::Buffers,
                Arg::Theme => MenuKind::Themes,
                Arg::HelpTopic => MenuKind::Topics,
                _ => MenuKind::Words,
            };
            if menu != MenuKind::Paths && !explicit && !(was_open && kind == menu) {
                editor.cmdline.completion.close();
                return;
            }
            if menu == MenuKind::Paths {
                editor.path_complete(command, arg == Arg::Directory, start, end, explicit);
            } else {
                arguments::rows(editor, arg, start, end);
            }
        }
    }
}
