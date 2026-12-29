//! Visual mode (charwise `v`, linewise `V`, block `Ctrl-V`): motions
//! extend the selection, verbs consume it. Its keys are the binding
//! table's `visual` section, walked before the grammar (0095 §2.3);
//! text prompts route through the shared pending owner — Visual has no
//! input state of its own (R7).

use strop_core::Range;
use strop_grammar::{self as grammar, Op};

use strop_core::selection::Selection;

use super::input::Action;
use super::{Editor, Mode};
use crate::keymap::Handler;
use crate::world::LinePos;
use strop_core::frontend_input::Key;

mod many;
pub(crate) mod repeat;
mod syntax_select;
pub(crate) mod verbs;

/// The Visual selection last left: `gv` restores it, `'<` and `'>` are
/// its ends.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LastVisual {
    /// The document its rows are in (`POS-2`).
    pub(crate) document: strop_core::id::DocumentId,
    pub(crate) anchor: crate::world::LinePos,
    pub(crate) head: crate::world::LinePos,
    pub(crate) mode: Mode,
}

impl Editor {
    pub(crate) fn feed_visual(&mut self, key: Key) {
        if key == Key::CtrlZ {
            self.request_suspend();
            return;
        }
        // gv's memory: the live visual range, refreshed per key — any
        // exit path (Esc, operator, yank) leaves the last range behind
        let p = self.sels().primary();
        self.editing.places.last_visual = Some(LastVisual {
            document: self.current(),
            anchor: LinePos::at(self.buf(), p.anchor),
            head: LinePos::at(self.buf(), p.head),
            mode: self.world.mode,
        });
        // A status range is a batch of file rows, not Visual's normal
        // select-by-pattern `s`. Never steal a pending motion's argument.
        let stage = key == Key::Char('s')
            && self.editing.walker.is_ground()
            && self.status_view().is_some()
            && self.status_key(key);
        if key == Key::Esc || stage {
            self.world.mode = Mode::Normal;
            self.editing.walker.clear();
            self.leave_visual_at_heads();
            self.clamp_cursor();
        } else {
            let action = self.editing.walker.feed_visual(key);
            self.dispatch_visual_action(action);
        }
        self.finish_visual_action();
    }

    /// Both a typed key and `.` can leave Visual. Only `gv` and the marks
    /// keep the selection; the next edit needs a caret, not a stale anchor.
    fn finish_visual_action(&mut self) {
        if matches!(self.world.mode, Mode::Normal | Mode::Insert) {
            self.editing.places.syntax_expand_stack.clear();
            let head = self.head();
            self.sels_mut().collapse_primary(head);
        }
    }

    /// `v` / `V` / `Ctrl-V`: enter that kind of Visual. Inside Visual the
    /// same key leaves it and another switches kind, keeping the anchor.
    pub(crate) fn enter_visual_mode(&mut self, target: Mode) {
        let visual = matches!(
            self.world.mode,
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock
        );
        if target == Mode::VisualBlock {
            // a block is one rectangle (keymap::cursors)
            self.sels_mut().collapse_extras();
        }
        if self.world.mode == target {
            self.world.mode = Mode::Normal;
            self.editing.places.syntax_expand_stack.clear();
            self.leave_visual_at_heads();
            self.clamp_cursor();
        } else if visual {
            self.world.mode = target;
        } else {
            self.editing.places.syntax_expand_stack.clear();
            // every cursor stretches (many-selections RFC §3)
            let head = self.head();
            let extras: Vec<Selection> = self
                .extra_selections()
                .iter()
                .map(|selection| Selection::cursor(selection.head))
                .collect();
            self.sels_mut().replace(Selection::cursor(head), extras);
            self.world.mode = target;
        }
    }

    /// Leaving Visual with several selections: each becomes a cursor at
    /// its head (many-selections RFC §3); a second Esc leaves one.
    pub(crate) fn leave_visual_at_heads(&mut self) {
        if self.sels().count() == 1 {
            return;
        }
        let head = self.head();
        let extras: Vec<usize> = self
            .extra_selections()
            .iter()
            .map(|selection| self.clamp_pos(selection.head))
            .collect();
        self.sels_mut().replace_cursors(head, extras);
    }

    /// A text object in Visual: select it, or extend the selection by it.
    pub(crate) fn select_visual_object(&mut self, command: &grammar::Command) {
        if self.defer_resolution(
            command,
            self.all_cursors(),
            super::resolution::ResolutionPurpose::VisualObject,
        ) {
            return;
        }
        let selected = {
            let oracle = super::resolution::syntax::tree_oracle(self);
            let oracle_ref = oracle
                .as_ref()
                .map(|o| o as &dyn strop_grammar::StructuralOracle);
            grammar::select_object_with_oracle(
                self.buf(),
                self.anchor(),
                self.head(),
                command,
                oracle_ref,
            )
        };
        // occurrence selections are real: every extra re-anchors on ITS
        // object (0049 §7.4 — this was primary-only)
        let extras = match self.resolved_many(command, &self.all_cursors()) {
            Ok(resolutions) => self
                .extra_selections()
                .iter()
                .zip(resolutions.iter().skip(1))
                .map(|(old, resolved)| match resolved {
                    Some(resolved) => strop_core::selection::Selection {
                        anchor: resolved.range.start.get(),
                        head: self
                            .buf()
                            .clamp_boundary(resolved.range.end.get().saturating_sub(1)),
                    },
                    None => *old,
                })
                .collect::<Vec<_>>(),
            Err(error) => {
                self.world.message = error;
                return;
            }
        };
        if let Some(selected) = selected {
            // The object places a new head; subsequent operators use its
            // screen column, not the column requested by an earlier `|` or `$`.
            self.view_mut().desired_column = None;
            self.sels_mut().replace(
                Selection {
                    anchor: selected.anchor,
                    head: selected.head,
                },
                extras,
            );
            self.world.mode = if selected.linewise {
                Mode::VisualLine
            } else {
                Mode::Visual
            };
        } else {
            self.sels_mut().set_extra_selections(extras);
        }
    }

    /// d/y/c/x over every charwise selection (0049 §7.4): occurrence
    /// selections are real ranges, so each one is yanked/deleted/
    /// changed — the batch is ONE undo unit, the register one
    /// newline-joined characterwise text (the normal cascade's rule).
    fn visual_operate_cascade(&mut self, op: Op, named: Option<char>) {
        let mut spans: Vec<((usize, usize), bool)> = std::iter::once((self.sels().primary(), true))
            .chain(self.extra_selections().iter().copied().map(|s| (s, false)))
            .map(|(selection, primary)| (self.selection_span(selection), primary))
            .collect();
        spans.sort_by_key(|(span, _)| span.0);
        spans.dedup_by_key(|(span, _)| *span); // identical ranges edit once
        let texts: Vec<String> = spans
            .iter()
            .map(|((start, end), _)| self.buf().slice_string(Range::charwise(*start, *end)))
            .collect();
        let register = super::Register::characterwise(texts.join("\n")).with_pieces(texts);
        if op == Op::Yank {
            self.yank_register(named, register);
            // helix rule: yank keeps the selections (and Visual mode)
            let flash = spans
                .iter()
                .find(|(_, primary)| *primary)
                .map_or(spans[0].0, |(span, _)| *span);
            self.flash(Range::charwise(flash.0, flash.1));
            return;
        }
        let step = self.open_step(self.current());
        self.apply_placed(
            spans
                .iter()
                .map(|((start, end), _)| {
                    strop_core::Replacement::new(Range::charwise(*start, *end), "")
                })
                .collect(),
            super::transact::EditIntent::Delete { linewise: false },
        );
        self.delete_register(named, register, false);
        // landings: each range start minus what lower deletes removed
        // (deletes applied bottom-up above)
        let mut shift = 0usize;
        let mut landings: Vec<(usize, bool)> = Vec::with_capacity(spans.len());
        for ((start, end), primary) in &spans {
            landings.push((*start - shift, *primary));
            shift += end - start;
        }
        let head = landings
            .iter()
            .find(|(_, primary)| *primary)
            .map(|(start, _)| *start)
            .unwrap_or(self.head());
        self.world.mode = Mode::Normal;
        self.view_mut().desired_column = None;
        self.sels_mut().replace_cursors(
            head,
            landings
                .iter()
                .filter(|(_, primary)| !*primary)
                .map(|(start, _)| *start),
        );
        if op == Op::Change {
            // the insert session closes the undo unit
            self.enter_insert_from("v...", Some(step));
        } else {
            self.close_step(step);
        }
        self.clamp_cursor();
        self.flash(Range::charwise(self.head(), self.head()));
    }

    fn toggle_visual_comments(&mut self) {
        if many::several(self) {
            return many::comment(self);
        }
        let column = self.buf().col_of(self.head());
        let (first, _) = verbs::selected_lines(self);
        let lines = self.selected_line_range();
        self.world.mode = Mode::Normal;
        self.set_head(self.buf().line_start(first) + column);
        self.toggle_comments(lines);
    }

    /// Toggle line comments on whole lines (`gc`, Visual `Ctrl-C`); the
    /// cursor keeps its line and column.
    pub(crate) fn toggle_comments(&mut self, lines: Range) {
        let head = self.head();
        let path = self.buf().path.clone();
        let edits = match strop_syntax::comments::toggle(path.as_deref(), self.buf(), lines) {
            Ok(edits) => edits,
            Err(error) => {
                // Neovim: with no comment syntax nothing changes, and the
                // buffer is 'modified' all the same
                self.mark_dirty();
                self.world.message = error;
                return;
            }
        };
        let step = self.open_step(self.current());
        if let Err(error) = self.apply(self.current(), self.buf().revision(), edits, true) {
            self.world.message = error.to_string();
            self.close_step(step);
            return;
        }
        self.close_step(step);
        self.set_head(head);
        self.clamp_cursor();
        self.flash(Range::charwise(lines.start, lines.start));
    }

    /// One typed visual action: motions extend, objects select, the
    /// table's rows act on the selection.
    fn dispatch_visual_action(&mut self, action: Action) {
        match action {
            Action::Pending => {}
            Action::Invalid(keys) => self.world.message = format!("not an editor command: {keys}"),
            Action::Unbound(keys) => self.world.message = format!("{keys} is not bound"),
            Action::QueryError(error) => self.world.message = error.to_string(),
            Action::EnterText { sigil, state } => self.begin_text_line(sigil, state),
            Action::Grammar(command) if command.op.is_none() => match command.target {
                grammar::Target::Object { .. } => self.select_visual_object(&command),
                grammar::Target::Match { .. } => self.select_match(&command),
                _ => self.move_cursor(&command),
            },
            Action::Grammar(_) => self.world.message = "operator needs a visual selection".into(),
            Action::Row {
                row,
                count,
                register,
                arg,
                key,
            } => match row.handler {
                Handler::Visual(verb) => {
                    let verb = |editor: &mut Editor| {
                        crate::editor::visual::verbs::visual_verb(
                            editor,
                            verb,
                            count,
                            register,
                            arg.unwrap_or('\0'),
                        )
                    };
                    match crate::keymap::cursors::cursors(row.id) {
                        Some(crate::keymap::cursors::Cursors::One(_)) => {
                            super::selecting::at_primary(self, verb)
                        }
                        _ => verb(self),
                    }
                }
                // the one place a selection command leaves Visual
                Handler::Selection(act) => {
                    act(self);
                    self.world.mode = Mode::Normal;
                    self.clamp_cursor();
                }
                // Visual-section Leaf rows (0049 §7: gb/gB occurrence
                // adding, v/V switching) execute their handler.
                Handler::Leaf(f) if row.sections.contains(&"visual") => f(self, key),
                _ => self.world.message = "command unavailable in visual mode".into(),
            },
        }
    }

    /// Visual `Space g h`: the history of the selected lines.
    pub(crate) fn selected_line_history(&mut self) {
        let (first, last) = verbs::selected_lines(self);
        self.open_line_history(first + 1, last + 1);
    }

    pub fn visual_range(&self) -> Option<Range> {
        self.visual_range_of(self.sels().primary())
    }

    /// Every extra selection's range in Visual (many-selections RFC §3),
    /// as the primary's is drawn.
    pub fn extra_visual_ranges(&self) -> Vec<Range> {
        self.extra_selections()
            .iter()
            .filter_map(|selection| self.visual_range_of(*selection))
            .collect()
    }

    /// The range one selection covers in the current Visual mode, lowered
    /// through `strop_kernel::grammar::visual_span` (#1143).
    pub(crate) fn visual_range_of(&self, selection: Selection) -> Option<Range> {
        use strop_kernel::grammar::{visual_span, VisualFacts, VisualMode};
        let (anchor, head) = (selection.anchor, selection.head);
        match self.world.mode {
            Mode::Visual => {
                // charwise-inclusive spans whole CHARS (0020 §10): the
                // +1 from a multibyte lead landed mid-char and panicked
                // (an end standing on a line's end takes its line break:
                // `v$`, or `vj` onto a shorter line)
                // — except the buffer's last line, which has none to take
                // — the whole break: a CRLF is one (plan 0108 D2)
                let buf = self.buf();
                let last = anchor.max(head);
                let line = buf.line_of(last);
                let at_line_end = last >= buf.line_end(line);
                let at_buffer_end = line >= buf.last_content_line() && at_line_end;
                let next_line_start = if !at_buffer_end && at_line_end {
                    buf.line_start(line + 1)
                } else {
                    last
                };
                let next_char_end = if !at_line_end {
                    buf.ceil_boundary(last.saturating_add(1).min(buf.len_bytes()))
                } else {
                    last
                };
                let lowered = visual_span(
                    anchor,
                    head,
                    VisualMode::Charwise,
                    VisualFacts {
                        buf_len: buf.len_bytes(),
                        first_line_start: 0,
                        after_last_line: 0,
                        at_line_end,
                        at_buffer_end,
                        next_line_start,
                        next_char_end,
                    },
                );
                Some(Range::charwise(lowered.start, lowered.end).with_inclusive(lowered.inclusive))
            }
            Mode::VisualLine => Some(self.line_range_of(selection)),
            _ => None,
        }
    }

    fn selected_line_range(&self) -> Range {
        self.line_range_of(self.sels().primary())
    }

    /// The whole lines one selection touches, lowered through
    /// `strop_kernel::grammar::visual_span` (#1143).
    pub(crate) fn line_range_of(&self, selection: Selection) -> Range {
        use strop_kernel::grammar::{visual_span, VisualFacts, VisualMode};
        let buf = self.buf();
        let (a, b) = verbs::lines_of(self, selection);
        let first_line_start = buf.line_start(a);
        let after_last_line = if b + 1 >= buf.len_lines() {
            buf.len_bytes()
        } else {
            buf.line_start(b + 1)
        };
        let lowered = visual_span(
            selection.anchor,
            selection.head,
            VisualMode::Linewise,
            VisualFacts {
                buf_len: buf.len_bytes(),
                first_line_start,
                after_last_line,
                at_line_end: false,
                at_buffer_end: false,
                next_line_start: 0,
                next_char_end: 0,
            },
        );
        Range::linewise(lowered.start, lowered.end)
    }
}
