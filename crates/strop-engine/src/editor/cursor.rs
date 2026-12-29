//! Selection-facing helpers (0014 wave 2): head/anchor accessors,
//! clamps, the multicursor cascade bookkeeping, scroll, flash.

use strop_core::{Range, Replacement};

use super::{Editor, Mode, FLASH_FOR};

/// A remembered place (`gv` area, `gi` position) as Vim keeps it: a line
/// that follows line inserts and deletes, and a column that does not
/// move with edits on its line.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LinePos {
    row: usize,
    col: usize,
}

impl LinePos {
    pub(crate) fn at(buf: &strop_core::Buffer, offset: usize) -> Self {
        let (row, col) = buf.point_of(offset);
        Self { row, col }
    }

    /// The byte offset now, the column held within its line and its break.
    pub(crate) fn offset(self, buf: &strop_core::Buffer) -> usize {
        let start = buf.line_start(self.row);
        let next_row = self.row.saturating_add(1);
        let next = if next_row < buf.len_lines() {
            buf.line_start(next_row)
        } else {
            buf.len_bytes()
        };
        start.saturating_add(self.col).min(next)
    }

    /// Follow one edit's rows (before its own line numbers shift).
    /// `opens_lines`: the edit only inserted whole lines at column 0 of
    /// row `old_end`, so the line that was there is now below them.
    pub(crate) fn through_edit(&mut self, old_end: usize, new_end: usize, opens_lines: bool) {
        self.row = if self.row > old_end || (opens_lines && self.row == old_end) {
            // `row > old_end`, so the difference is at least one.
            self.row.abs_diff(old_end).saturating_add(new_end)
        } else {
            self.row.min(new_end)
        };
    }
}

impl Editor {
    /// The primary cursor's byte offset (was the `cursor` field).
    #[inline]
    pub fn head(&self) -> usize {
        self.sels().primary().head
    }

    /// Move the primary head. Outside Visual a caret stays a caret: its
    /// anchor moves with it, so no anchor is left behind at an offset
    /// the text since lost (plan 0108 D2). A stretched selection (an
    /// occurrence seed, a snippet placeholder) keeps its anchor.
    #[inline]
    pub fn set_head(&mut self, pos: impl Into<strop_core::id::ByteOffset>) {
        self.view_mut().desired_column = None;
        let pos = pos.into().get();
        let primary = self.sels().primary();
        let visual = matches!(
            self.mode,
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock
        );
        if !visual && primary.anchor == primary.head {
            self.sels_mut().collapse_primary(pos);
        } else {
            self.sels_mut().set_head(pos);
        }
    }

    /// The visual anchor (== head when not in visual mode).
    #[inline]
    pub fn anchor(&self) -> usize {
        self.sels().primary().anchor
    }

    /// Extra selections beyond the primary (0013).
    pub fn extra_selections(&self) -> &[strop_core::selection::Selection] {
        self.sels().extra_heads()
    }

    pub(crate) fn flash(&mut self, range: Range) {
        self.view.presentation.flash = Some((range, self.tape.now()));
    }

    pub fn flash_range(&self) -> Option<Range> {
        self.view.presentation.flash.and_then(|(range, at)| {
            (self.tape.now().monotonic_ms.saturating_sub(at.monotonic_ms)
                < FLASH_FOR.as_millis() as u64)
                .then_some(range)
        })
    }

    pub(crate) fn clamp_cursor(&mut self) {
        let line = self.buf().line_of(self.head());
        let start = self.buf().line_start(line);
        let end = self.buf().line_end(line);
        // Insert types there; charwise Visual selects the line break there
        let max = if matches!(self.mode, Mode::Insert | Mode::Visual) {
            end
        } else {
            end.max(start + 1) - 1
        };
        let pos = self
            .buf()
            .clamp_boundary(self.head().clamp(start, max.max(start)));
        // a composing mark is part of the cell before it (Vim's cursor
        // never rests on one)
        let pos = if self.mode == Mode::Insert {
            pos
        } else {
            self.buf().cluster_start(pos)
        };
        self.set_head(pos);
    }

    /// Clamp one position the way clamp_cursor clamps the primary.
    pub(crate) fn clamp_pos(&self, pos: usize) -> usize {
        let line = self.buf().line_of(pos);
        let start = self.buf().line_start(line);
        let end = self.buf().line_end(line);
        // Insert types there; charwise Visual selects the line break there
        let max = if matches!(self.mode, Mode::Insert | Mode::Visual) {
            end
        } else {
            end.max(start + 1) - 1
        };
        let pos = self.buf().clamp_boundary(pos.clamp(start, max.max(start)));
        if self.mode == Mode::Insert {
            pos
        } else {
            self.buf().cluster_start(pos)
        }
    }

    /// The charwise-inclusive `[start, end)` byte span a selection
    /// covers (visual mode's rule: the head char is inside, 0049 §7).
    pub(crate) fn selection_span(
        &self,
        selection: strop_core::selection::Selection,
    ) -> (usize, usize) {
        let (start, last) = selection.range();
        let end = self
            .buf()
            .ceil_boundary((last + 1).min(self.buf().len_bytes()));
        (start, end.min(self.buf().len_bytes()))
    }

    /// Every cursor position, primary first (0013 §3).
    pub(crate) fn all_cursors(&self) -> Vec<usize> {
        self.sels().heads()
    }

    /// Restore the invariant after any cascade: selections that met merge
    /// (kernel `selections::merge`), so the `N×` count is true.
    pub(crate) fn merge_cursors(&mut self) {
        self.sels_mut().merge();
    }

    /// Insert `text` at each of `positions` (pre-edit, sorted, deduped) as
    /// one batch: all of them or none (a refusal in a collection view's
    /// chrome leaves every cursor's text as it was, 0108 B5). The commit
    /// moves every cursor endpoint through the inserts (0013 §3): a cursor
    /// shifts by its own insert and every insert before it.
    pub(crate) fn mirror_insert(&mut self, positions: &[usize], text: &str) {
        let edits: Vec<Replacement> = positions
            .iter()
            .map(|&at| Replacement::new(Range::charwise(at, at), text))
            .collect();
        if !self.apply_here(edits) {
            return;
        }
        // 0069 D05: snippet tabstops follow the same mirrored edit. Each
        // insert's new start comes from one pass (kernel
        // `selections::offsets`, proved equal to folding `map_through_edits`
        // over the inserts before it); right affinity.
        if self.insert_session.snippet.is_some() {
            let applied: Vec<(usize, usize, usize)> =
                positions.iter().map(|&at| (at, at, text.len())).collect();
            let mut starts = vec![0; applied.len()];
            strop_kernel::selections::offsets(&applied, &mut starts);
            let map = |old: usize| match applied.partition_point(|&(at, _, _)| at <= old) {
                0 => old,
                k => starts[k - 1] + text.len() + (old - applied[k - 1].0),
            };
            self.snippet_map(map);
        }
    }

    /// Fixture hook (tests and benches only): a cursor on the same column of
    /// the line below the lowest cursor, how a stack of cursors is built
    /// without driving the multi-cursor commands.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_add_cursor_below(&mut self) {
        let base = self
            .sels()
            .heads()
            .into_iter()
            .max()
            .unwrap_or_else(|| self.head());
        let next = self.buf().line_of(base) + 1;
        // the phantom line past a trailing newline is not a cursor home
        if next >= self.buf().len_lines() || self.buf().line_start(next) >= self.buf().len_bytes() {
            return;
        }
        let col = self.buf().col_of(base);
        let start = self.buf().line_start(next);
        let end = self.buf().line_end(next);
        let pos = (start + col).min(end.saturating_sub(1).max(start));
        self.sels_mut().plant_extra(pos);
    }

    /// Normal-mode Esc: collapse to the primary cursor (0013 §3) and
    /// end any occurrence session (0049 §7) — the stretched seed
    /// collapses with it.
    pub(crate) fn collapse_cursors(&mut self) {
        let occurrence = self.places.selecting.occurrence.take().is_some();
        if occurrence {
            let head = self.head();
            self.sels_mut().collapse_primary(head);
        }
        if self.sels().count() > 1 {
            self.sels_mut().collapse_extras();
            self.message = "1 cursor".into();
        } else if occurrence {
            self.message = "occurrence selection cleared".into();
        }
    }

    /// Keep the cursor on screen; `rows` = text area height. The
    /// render loop calls this every frame, so it doubles as the
    /// viewport-height feed for the H/M/L/zz/ctrl-d family.
    pub fn scroll_to_cursor(&mut self, rows: usize) {
        self.view_rows = rows;
        let line = self.buf().line_of(self.head());
        let lines = self.buf().len_lines();
        self.view_mut().view_top =
            strop_kernel::viewport::follow(self.view_top(), line, rows, lines);
    }

    // ---- marks: `gm{a}`, `'{a}` / `` `{a} ``, and the marks Vim keeps itself:
    // `<` `>` (the last Visual selection), `'` `` ` `` (where the last jump left
    // from), `.` (the last change), `^` (where Insert was last left). Letter
    // marks move with the text (`transact::settle`).

    /// `gm{a}`: set mark a at the cursor.
    pub(crate) fn set_mark(&mut self, mark: char) {
        self.places
            .marks
            .insert(mark, (self.current(), self.head()));
        self.message = format!("mark {mark} set");
    }

    /// Where mark `name` points in the current buffer.
    pub(crate) fn mark_offset(&self, name: char) -> Option<usize> {
        let clamp = |offset: usize| {
            self.buf()
                .clamp_boundary(offset.min(self.buf().len_bytes()))
        };
        match name {
            '<' => self.last_visual_here().map(|last| {
                clamp(
                    last.anchor
                        .offset(self.buf())
                        .min(last.head.offset(self.buf())),
                )
            }),
            '>' => self.last_visual_here().map(|last| {
                clamp(
                    last.anchor
                        .offset(self.buf())
                        .max(last.head.offset(self.buf())),
                )
            }),
            '\'' | '`' => self
                .view()
                .jumps
                .entries
                .last()
                .filter(|record| record.document == self.current())
                .map(|record| clamp(record.offset)),
            '.' => self.buf().history().change_positions().first().copied(),
            '^' => self
                .last_insert_here()
                .map(|at| clamp(at.offset(self.buf()))),
            name => self
                .places
                .marks
                .get(&name)
                .filter(|(document, _)| *document == self.current())
                .map(|(_, offset)| clamp(*offset)),
        }
    }

    /// (name, 1-based line, trimmed line text) per set mark, name-sorted —
    /// the which-key mark cards' live rows (0047 §3).
    pub(crate) fn mark_rows(&self) -> Vec<(char, usize, String)> {
        let mut rows: Vec<_> = self
            .places
            .marks
            .iter()
            .filter_map(|(name, (document, offset))| {
                let doc = self.docs.get(*document)?;
                let line = doc.buf().line_of(*offset);
                let text =
                    crate::view::clip::clip_end(doc.buf().line_text(line).trim(), 48).into_owned();
                Some((*name, line + 1, text))
            })
            .collect();
        rows.sort_by_key(|row| row.0);
        rows
    }

    /// `` `{a} `` (`exact`) / `'{a}` (the line's first non-blank): jump to
    /// a mark, switching buffer if a letter mark lives in another one.
    pub(crate) fn jump_mark(&mut self, mark: char, exact: bool) {
        let target = match self.places.marks.get(&mark).copied() {
            Some(target) => Some(target),
            None => self
                .mark_offset(mark)
                .map(|offset| (self.current(), offset)),
        };
        match target {
            Some((buf, offset)) if self.docs.get(buf).is_some() => {
                self.push_jump();
                if buf != self.current() {
                    self.switch_to_target(buf);
                    self.discover_git();
                }
                let mut at = self
                    .buf()
                    .clamp_boundary(offset.min(self.buf().len_bytes()));
                if !exact {
                    let line = self.buf().line_of(at);
                    let (start, end) = (self.buf().line_start(line), self.buf().line_end(line));
                    at = (start..end)
                        .find(|at| !matches!(self.buf().byte(*at), b' ' | b'\t'))
                        .unwrap_or(end);
                }
                self.set_head(at);
                self.clamp_cursor();
                self.place_jump_target();
            }
            Some(_) => self.message = format!("mark {mark} is no longer available"),
            // a Vim hand that typed `ma` learns the key at the first jump
            None if mark.is_ascii_alphabetic() => {
                self.message = format!("mark {mark} not set (gm{mark} sets it)")
            }
            None => self.message = format!("mark {mark} not set"),
        }
    }
}
