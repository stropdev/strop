//! Selection-facing helpers (0014 wave 2): head/anchor accessors,
//! clamps, the multicursor cascade bookkeeping, scroll, flash.

use strop_core::Range;

use super::{Editor, Mode, CURSOR_FADE_MS, FLASH_FOR};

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
        self.presentation.flash = Some((range, self.tape.now()));
    }

    pub fn flash_range(&self) -> Option<Range> {
        self.presentation.flash.and_then(|(range, at)| {
            (self.tape.now().monotonic_ms.saturating_sub(at.monotonic_ms)
                < FLASH_FOR.as_millis() as u64)
                .then_some(range)
        })
    }

    /// While the cursor fade-in runs: its progress in percent
    /// (0064 §2). Presentation-only — None once the window closes, and
    /// the final frame is exactly the unfaded cursor. Progress is
    /// quantized over the window, so a terminal that cannot hold the
    /// 16 ms paint cadence simply shows fewer, larger steps.
    pub fn cursor_fade_progress(&self) -> Option<u8> {
        if !self.config.cursor_fade {
            return None;
        }
        let at = self.presentation.cursor_fade?;
        let elapsed = self.tape.now().monotonic_ms.saturating_sub(at.monotonic_ms);
        (elapsed < CURSOR_FADE_MS).then_some((elapsed * 100 / CURSOR_FADE_MS) as u8)
    }

    /// Fade retrigger bookkeeping, run after every recorded action
    /// (0064 §2): focus returns, pane/buffer switches and jumps beyond
    /// half a screen restart the fade; ordinary typing and small
    /// motions keep the cursor steadily visible.
    pub(crate) fn track_cursor_fade(&mut self, focus_gained: bool) {
        if !self.config.cursor_fade || self.docs.is_empty() {
            return;
        }
        let mark = (
            self.active_pane,
            self.current(),
            self.buf().line_of(self.head()),
        );
        let jumped = match self.presentation.fade_track.replace(mark) {
            Some((pane, doc, line)) => {
                pane != mark.0
                    || doc != mark.1
                    || mark.2.abs_diff(line) > (self.view_rows / 2).max(4)
            }
            None => false,
        };
        if focus_gained || jumped {
            self.presentation.cursor_fade = Some(self.tape.now());
        }
    }

    pub fn clamp_cursor(&mut self) {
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
        self.buf().clamp_boundary(pos.clamp(start, max.max(start)))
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

    /// Insert `text` at each of `positions` (pre-edit, sorted, deduped),
    /// back to front, then move every cursor endpoint through the inserts
    /// that applied (0013 §3): a cursor shifts by its own insert and every
    /// insert below it. A refused insert (a collection view's chrome) moves
    /// nothing (0108 B5). Each insert's new start comes from one pass
    /// (kernel `selections::offsets`, proved equal to folding
    /// `map_through_edits` over the inserts before it), so N cursors cost
    /// N log N, not N².
    pub(crate) fn mirror_insert(&mut self, positions: &[usize], text: &str) {
        let mut applied = Vec::with_capacity(positions.len());
        for &at in positions.iter().rev() {
            if self.buf_mut().insert(at, text) {
                applied.push((at, at, text.len()));
            }
        }
        applied.reverse();
        let mut starts = vec![0; applied.len()];
        strop_kernel::selections::offsets(&applied, &mut starts);
        // right affinity: an endpoint moves with the last insert at or
        // before it, to past that insert's text
        let map = |old: usize| match applied.partition_point(|&(at, _, _)| at <= old) {
            0 => old,
            k => starts[k - 1] + text.len() + (old - applied[k - 1].0),
        };
        // remap every endpoint: stretched selections (occurrences, 0049
        // §7.4) keep their anchors and direction through mirrored edits
        self.sels_mut().map_positions(map);
        // 0069 D05: snippet tabstops follow the same mirrored edit
        if self.snippet.is_some() {
            self.snippet_map(map);
        }
    }

    /// `Q` is planting cursors (#354): motions move only the primary.
    pub fn planting(&self) -> bool {
        self.selecting.planting.is_some()
    }

    /// `Space c` / `Space C` (helix's `C` / `Alt-C`): a cursor on the same
    /// column of the line below the lowest cursor, or above the highest —
    /// how vertical cursor stacks are built; a count repeats it.
    pub(crate) fn add_cursor_line(&mut self, below: bool) {
        if self.buf().readonly {
            self.message = "readonly buffer".into();
            return;
        }
        let heads = self.sels().heads();
        let base = if below {
            heads.iter().copied().max()
        } else {
            heads.iter().copied().min()
        }
        .unwrap_or_else(|| self.head());
        let line = self.buf().line_of(base);
        // the phantom line past a trailing newline is not a cursor home
        let target = if below {
            Some(line + 1).filter(|&next| {
                next < self.buf().len_lines()
                    && self.buf().line_start(next) < self.buf().len_bytes()
            })
        } else {
            line.checked_sub(1)
        };
        let Some(target) = target else {
            self.message = if below {
                "no line below"
            } else {
                "no line above"
            }
            .into();
            return;
        };
        let col = self.buf().col_of(base);
        let start = self.buf().line_start(target);
        let end = self.buf().line_end(target);
        let pos = (start + col).min(end.saturating_sub(1).max(start));
        self.sels_mut().plant_extra(pos);
        let n = self.sels().count();
        self.message = format!("{n} cursors");
    }

    /// Normal-mode Esc: collapse to the primary cursor (0013 §3) and
    /// end any occurrence session (0049 §7) — the stretched seed
    /// collapses with it.
    pub(crate) fn collapse_cursors(&mut self) {
        let occurrence = self.selecting.occurrence.take().is_some();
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
    // marks move with the text (`transact::sync_document`).

    /// `gm{a}`: set mark a at the cursor.
    pub(crate) fn set_mark(&mut self, mark: char) {
        self.marks.insert(mark, (self.current(), self.head()));
        self.message = format!("mark {mark} set");
    }

    /// Where mark `name` points in the current buffer.
    pub(crate) fn mark_offset(&self, name: char) -> Option<usize> {
        let clamp = |offset: usize| {
            self.buf()
                .clamp_boundary(offset.min(self.buf().len_bytes()))
        };
        match name {
            '<' => self.last_visual.map(|last| {
                clamp(
                    last.anchor
                        .offset(self.buf())
                        .min(last.head.offset(self.buf())),
                )
            }),
            '>' => self.last_visual.map(|last| {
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
            '^' => self.last_insert_pos.map(|at| clamp(at.offset(self.buf()))),
            name => self
                .marks
                .get(&name)
                .filter(|(document, _)| *document == self.current())
                .map(|(_, offset)| clamp(*offset)),
        }
    }

    /// (name, 1-based line, trimmed line text) per set mark, name-sorted —
    /// the which-key mark cards' live rows (0047 §3).
    pub fn mark_rows(&self) -> Vec<(char, usize, String)> {
        let mut rows: Vec<_> = self
            .marks
            .iter()
            .filter_map(|(name, (document, offset))| {
                let doc = self.docs.get(*document)?;
                let line = doc.buf.line_of(*offset);
                let text: String = doc.buf.line_text(line).trim().chars().take(48).collect();
                Some((*name, line + 1, text))
            })
            .collect();
        rows.sort_by_key(|row| row.0);
        rows
    }

    /// `` `{a} `` (`exact`) / `'{a}` (the line's first non-blank): jump to
    /// a mark, switching buffer if a letter mark lives in another one.
    pub(crate) fn jump_mark(&mut self, mark: char, exact: bool) {
        let target = match self.marks.get(&mark).copied() {
            Some(target) => Some(target),
            None => self
                .mark_offset(mark)
                .map(|offset| (self.current(), offset)),
        };
        match target {
            Some((buf, offset)) if self.docs.get(buf).is_some() => {
                self.push_jump();
                if buf != self.current() {
                    self.switch_to(buf);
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
