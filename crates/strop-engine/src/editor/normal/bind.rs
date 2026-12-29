//! Binding (0095 §2.1): some targets name editor state the pure resolver
//! cannot see — a mark, a line of the window, "the last search". The
//! parser emits them unbound; this fills them in immediately before
//! resolution. Dot-repeat keeps the unbound command, so `.` reads the
//! mark or the search again.

use std::borrow::Cow;

use strop_grammar::{Command, Motion, Target, WindowLine};

use crate::editor::Editor;

/// `command` with its editor-bound target filled in; `Err` is the
/// message for a target that names nothing (an unset mark).
/// The search `n` and `N` repeat.
fn previous_search(editor: &Editor) -> Result<&super::super::LastSearch, &'static str> {
    editor
        .editing
        .repeat
        .last_search
        .as_ref()
        .ok_or("no previous search")
}

pub(crate) fn bind_command<'a>(
    editor: &Editor,
    command: &'a Command,
) -> Result<Cow<'a, Command>, String> {
    let wrap = crate::editor::wrap::options(editor);
    let wrap_width = if wrap.wrap {
        crate::editor::wrap::active_width(editor)
    } else {
        0
    };
    let screen_layout = || strop_grammar::ScreenLayout {
        tab_width: editor.cur_indent().tab,
        allow_eol: editor.mode() != crate::editor::Mode::Normal && command.op.is_none(),
        wrap,
        wrap_width,
    };
    let target = match &command.target {
        Target::Motion(motion) => match bind_motion(editor, command, motion, screen_layout)? {
            Some(bound_cmd) => return Ok(Cow::Owned(bound_cmd)),
            None => return Ok(Cow::Borrowed(command)),
        },
        Target::Match {
            backward,
            query: None,
        } => Target::Match {
            backward: *backward,
            query: Some(previous_search(editor)?.query.clone()),
        },
        _ => return Ok(Cow::Borrowed(command)),
    };
    let mut bound = command.clone();
    bound.target = target;
    Ok(Cow::Owned(bound))
}

fn bind_motion(
    editor: &Editor,
    command: &Command,
    motion: &Motion,
    screen_layout: impl Fn() -> strop_grammar::ScreenLayout,
) -> Result<Option<Command>, String> {
    let target = match motion {
        Motion::Mark {
            name,
            exact,
            at: None,
        } => Target::Motion(Motion::Mark {
            name: *name,
            exact: *exact,
            at: Some(
                editor
                    .mark_offset(*name)
                    .ok_or_else(|| format!("mark {name} not set"))?,
            ),
        }),
        Motion::Window { which, line: None } => {
            let rows = editor.view_rows();
            let (top, count) = (editor.view_top(), command.count.unwrap_or(1));
            let line = match which {
                WindowLine::Top => top + count.saturating_sub(1),
                WindowLine::Bottom => {
                    (top + rows.saturating_sub(1)).saturating_sub(count.saturating_sub(1))
                }
                WindowLine::Middle => top + rows.saturating_sub(1) / 2,
            };
            Target::Motion(Motion::Window {
                which: *which,
                line: Some(line.min(editor.buf().last_content_line())),
            })
        }
        Motion::Column { .. } => Target::Motion(Motion::Column {
            layout: screen_layout(),
        }),
        Motion::ScreenDown { .. } | Motion::ScreenUp { .. } => {
            let layout = screen_layout();
            let column = Some(if layout.wrap.wrap && layout.wrap_width > 0 {
                editor.view().desired_column.unwrap_or_else(|| {
                    strop_core::id::DisplayColumn::new(crate::editor::wrap::visual_col(
                        editor,
                        editor.current(),
                        editor.head(),
                        layout.wrap_width,
                    ))
                })
            } else {
                editor.wanted_cell()
            });
            Target::Motion(if matches!(motion, Motion::ScreenDown { .. }) {
                Motion::ScreenDown { column, layout }
            } else {
                Motion::ScreenUp { column, layout }
            })
        }
        Motion::ScreenLineStart { .. } => Target::Motion(Motion::ScreenLineStart {
            layout: screen_layout(),
        }),
        Motion::ScreenFirstNonBlank { .. } => Target::Motion(Motion::ScreenFirstNonBlank {
            layout: screen_layout(),
        }),
        Motion::ScreenLineEnd { .. } => Target::Motion(Motion::ScreenLineEnd {
            layout: screen_layout(),
        }),
        Motion::Down { .. } | Motion::Up { .. } => {
            let column = Some(editor.wanted_cell());
            let layout = screen_layout();
            Target::Motion(if matches!(motion, Motion::Down { .. }) {
                Motion::Down { column, layout }
            } else {
                Motion::Up { column, layout }
            })
        }
        Motion::RepeatFind { reverse } => {
            let (ch, backward, till) = editor.editing.repeat.last_find.ok_or("no previous find")?;
            let backward = backward ^ reverse;
            let mut bound = command.clone();
            bound.target = Target::Motion(Motion::FindChar { ch, till, backward });
            if till && till_is_adjacent(editor, ch, backward) {
                bound.count = Some(command.count.unwrap_or(1) + 1);
            }
            return Ok(Some(bound));
        }
        Motion::RepeatSearch { reverse } => {
            let search = previous_search(editor)?;
            Target::Motion(if search.backward ^ reverse {
                Motion::SearchBackward(search.query.clone())
            } else {
                Motion::Search(search.query.clone())
            })
        }
        _ => return Ok(None),
    };
    let mut bound = command.clone();
    bound.target = target;
    Ok(Some(bound))
}

/// The next `ch` in this direction is the character right beside the
/// cursor, where a `t` / `T` would not move.
fn till_is_adjacent(editor: &Editor, ch: char, backward: bool) -> bool {
    let head = editor.head();
    strop_grammar::find_character(editor.buf(), head.into(), ch, backward, 1).is_some_and(
        |target| {
            let landing = if backward {
                editor.buf().ceil_boundary(target.get() + 1)
            } else {
                editor.buf().clamp_boundary(target.get().saturating_sub(1))
            };
            landing == head
        },
    )
}
