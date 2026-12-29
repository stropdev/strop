//! normal/execute.rs — the operator engine + editing entry points.

use strop_core::{Range, Replacement};
use strop_grammar::{self as grammar, Command, Op};

use crate::editor::transact::EditIntent;
use crate::editor::Editor;

use super::operators::{Operand, Operation};

impl Editor {
    /// Run an operator command. `typed` is the command as the keys spelled
    /// it: dot-repeat keeps that form, so `.` binds marks and the last
    /// search afresh.
    pub(crate) fn execute(&mut self, typed: &Command) {
        let bound = match crate::editor::normal::bind::bind_command(self, typed) {
            Ok(bound) => bound.into_owned(),
            Err(message) => {
                self.world.message = message;
                return;
            }
        };
        let cmd = &bound;
        if self.defer_resolution(
            cmd,
            self.all_cursors(),
            super::super::resolution::ResolutionPurpose::Execute,
        ) {
            return;
        }
        let Some(op) = cmd.op else {
            return;
        };
        if !self.register_writable(cmd.register) {
            return;
        }
        self.note_search(cmd);
        // the cascade (0013 §3) IS the plan (0014 §3): preview renders
        // these same targets — one object, no preview/execute drift
        let plan = match self.resolved_plan(cmd, &self.all_cursors()) {
            Ok(Some(plan)) => plan,
            // vim: a motion that fails cancels the operator, quietly
            Ok(None) => {
                if matches!(
                    cmd.target,
                    grammar::Target::Motion(
                        grammar::Motion::ScreenDown { .. } | grammar::Motion::ScreenUp { .. }
                    )
                ) {
                    // … but gj/gk have moved as far as they could by then
                    let mut motion = cmd.clone();
                    motion.op = None;
                    self.move_cursor(&motion);
                } else if let Some(head) = grammar::cursor_after_refusal(self.buf(), cmd) {
                    self.set_head(head);
                }
                return;
            }
            // a refused query is typed (R5) — it surfaces, never
            // masquerades as "no target"
            Err(error) => {
                self.world.message = error.to_string();
                return;
            }
        };
        // semantic dot-repeat (0014): `.` re-resolves this command from
        // the new position — it never replays a stale key string through
        // a changed keymap. Only a command that found its target is kept.
        if !matches!(op, Op::Yank | Op::Filter) && !op.missing() {
            self.editing
                .repeat
                .dot
                .record(crate::editor::dot::Change::Command(typed.clone()));
        }
        let operands: Vec<Operand> = plan
            .targets
            .iter()
            .map(|target| Operand {
                cursor: target.cursor,
                range: target.range,
                origin: target.origin,
                end_adjusted: target.end_adjusted,
            })
            .collect();
        let column = operands
            .iter()
            .find(|operand| operand.cursor == self.head())
            .or(operands.first())
            .and_then(|operand| crate::editor::normal::operators::kept_column(self, op, operand));
        // `>$`, `>g_`: the cursor wanted the line's end and gets it
        let column = match (op, &cmd.target) {
            (
                Op::Indent | Op::Dedent,
                grammar::Target::Motion(grammar::Motion::LineEnd | grammar::Motion::LastNonBlank),
            ) => column.map(|_| strop_core::id::DisplayColumn::new(usize::MAX)),
            _ => column,
        };
        crate::editor::normal::operators::apply_operator(
            self,
            Operation {
                op,
                register: cmd.register,
                shift_levels: 1,
                operands: &operands,
                reg_one: crate::editor::registers::reg_one_motion(&cmd.target),
                keys: &cmd.keys,
                column,
            },
        );
    }

    /// `r<c>` at each cursor (many-selections RFC §1).
    pub(super) fn replace_char_each(&mut self, c: char, count: usize) {
        crate::editor::selecting::each_cursor(
            self,
            |editor, at| (at, editor.replaced_end(at, count).unwrap_or(at)),
            |editor| editor.replace_char_n(c, count),
        );
    }

    /// Where `count` grapheme clusters from `cursor` end on its line, when
    /// the line holds that many.
    fn replaced_end(&self, cursor: usize, count: usize) -> Option<usize> {
        let line_end = self.buf().line_end(self.buf().line_of(cursor));
        if cursor >= line_end || count == 0 {
            return None;
        }
        let rest = self.buf().text().byte_slice(cursor..line_end);
        strop_core::layout::RopeGraphemes::new(rest, self.cur_indent().tab)
            .nth(count - 1)
            .map(|(span, cluster)| cursor + span.byte + cluster.len())
    }

    /// `[count]r<c>` replaces exactly that many characters on this line.
    fn replace_char_n(&mut self, c: char, count: usize) {
        let cursor = self.head();
        if c == '\n' {
            return;
        }
        let Some(end) = self.replaced_end(cursor, count) else {
            return;
        };
        let text = c.encode_utf8(&mut [0; 4]).repeat(count);
        self.step(self.current(), |editor, _step| {
            editor.apply_placed(
                vec![Replacement::new(Range::charwise(cursor, end), text.clone())],
                EditIntent::Plain,
            );
        });
        self.set_head(cursor + text.len() - c.len_utf8()); // last replaced char
        self.flash(Range::charwise(self.head(), self.head()));
        super::edits::record_keys(self, format!("{count}r{c}"));
    }

    /// > / < applied to every line a resolved range covers.
    pub(crate) fn apply_indent(&mut self, range: Range, right: bool, levels: usize) {
        let line = self.buf().line_of(range.start);
        let last = self.buf().line_of(range.end.saturating_sub(1)) + 1;
        let amount = self.cur_indent().width.saturating_mul(levels);
        for l in line..last {
            self.shift_line(l, right, amount);
        }
        // A shift sets 'modified' even at the margin, but does not detach
        // the saved history node: undoing a shift back to disk is clean.
        self.mark_modified();
        self.set_head(self.buf().line_start(line));
        self.clamp_cursor();
    }

    /// `a`: append after the char under each cursor (multibyte-honest).
    pub(crate) fn append(&mut self) {
        crate::editor::selecting::move_each(self, |editor, at| {
            editor
                .buf()
                .ceil_boundary(at + 1)
                .min(editor.buf().line_end(editor.buf().line_of(at)))
        });
        self.enter_insert_from("a", None);
    }

    /// `A`: append at each cursor's line end.
    pub(crate) fn append_eol(&mut self) {
        crate::editor::selecting::move_each(self, |editor, at| {
            editor.buf().line_end(editor.buf().line_of(at))
        });
        self.enter_insert_from("A", None);
    }

    /// `o`: open a line below, auto-indented. Dot-repeat replays `o`
    /// itself, which re-derives the indent — recording it would double it.
    pub(crate) fn open_below(&mut self) {
        let Some(edits) = self.resolve_indentation(crate::world::structural_indent::Trigger::Below)
        else {
            return;
        };
        self.editing.insert_session.insert_open = edits
            .iter()
            .find(|edit| edit.cursor.get() == self.head())
            .map(|edit| edit.text.clone());
        self.enter_insert_from("o", None);
        self.apply_indentation(&edits);
    }

    /// `O`: open above, inheriting the current line rather than deepening it.
    pub(crate) fn open_above(&mut self) {
        let Some(edits) = self.resolve_indentation(crate::world::structural_indent::Trigger::Above)
        else {
            return;
        };
        self.editing.insert_session.insert_open = edits
            .iter()
            .find(|edit| edit.cursor.get() == self.head())
            .map(|edit| edit.text.clone());
        self.enter_insert_from("O", None);
        self.apply_indentation(&edits);
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::Editor;
    use strop_core::Buffer;

    #[test]
    fn dot_repeats_x_instead_of_an_earlier_linewise_delete() {
        let mut editor = Editor::new(Buffer::from_text("one\ntwo\nthree\nfour\n"));
        editor.feed_text("ddx");
        assert_eq!(editor.buf().text().to_string(), "wo\nthree\nfour\n");

        editor.feed_text(".");
        assert_eq!(editor.buf().text().to_string(), "o\nthree\nfour\n");
        assert_eq!(editor.head(), 0);
        assert_eq!(editor.register(None).text, "w");
    }
}
