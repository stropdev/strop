//! Insert mode: text in, Esc out. Every session is recorded so
//! dot-repeat can replay both the command and the inserted text.
//! Newlines preserve the buffer's line-ending style (0031 R5): Enter
//! and replay both insert the document's own break, CRLF or LF.

use super::Editor;
use crate::world::transact::Step;
use crate::world::{LinePos, Mode};
use strop_core::frontend_input::Key;
pub(crate) mod keys;
pub(crate) mod replay;

impl Editor {
    /// The buffer's line-ending for NEW lines: the first line's break
    /// decides (vim's fileformat rule on one buffer) — `\r\n` when
    /// line 0 ends CRLF, `\n` otherwise. A break-less buffer defaults
    /// to LF.
    pub(crate) fn newline_str(&self) -> &'static str {
        let buf = self.buf();
        if buf.len_bytes() == 0 {
            return "\n";
        }
        // line_end(0) is the content end: the byte at it is the break
        // (or the \r of a CRLF pair) when the file has a first break
        let e = buf.line_end(0);
        match buf.byte_at(e) {
            Some(b'\r') if buf.byte_at(e + 1) == Some(b'\n') => "\r\n",
            Some(b'\n') => "\n",
            _ => "\n",
        }
    }

    /// Enter insert mode and start recording (dot-repeat, 0001 §2.1).
    /// `keys` is what got us here (`i`, `o`, `ci[`, …).
    /// `step` is the undo step the operator that opened Insert already
    /// holds (`c`, `s`): the deletion and the typed text are one step.
    pub(crate) fn enter_insert_from(&mut self, keys: &str, step: Option<Step>) {
        self.own_insert_step(step);
        if !matches!(keys, "o" | "O") {
            self.editing.insert_session.insert_open = None;
        }
        self.world.mode = Mode::Insert;
        self.editing.insert_session.insert_keys.origin = None;
        self.editing.insert_session.insert_keys.replaced = None;
        self.editing.insert_session.recording_insert = Some(String::new());
        self.editing.insert_session.insert_replay = Some(Vec::new());
        // plain entries remember their own key; a change recorded itself
        // before it opened Insert
        if matches!(keys, "i" | "a" | "A" | "o" | "O") {
            self.editing
                .repeat
                .dot
                .enter(super::dot::Change::Keys(keys.into()));
        }
    }

    /// The Insert session owns one undo step, with the operator that opened
    /// it when there is one; entering again while a session is live joins it.
    pub(crate) fn own_insert_step(&mut self, step: Option<Step>) {
        let document = self.current();
        let step = step.unwrap_or_else(|| self.open_step(document));
        if self.editing.insert_session.insert_keys.step.is_none() {
            if let Some(previous) = self.editing.insert_session.insert_keys.step.replace(step) {
                self.close_step(previous);
            }
        } else {
            self.close_step(step);
        }
    }

    pub(crate) fn insert_register(&mut self, name: Option<char>) {
        self.paste_from(name, super::registers::PasteDestination::Insert);
    }

    /// An electric key: its edits are planned against one revision before
    /// any cursor moves, and a deferred plan keeps the same ordered input.
    fn insert_structural(&mut self, key: Key, trigger: crate::world::structural_indent::Trigger) {
        let Some(edits) = self.resolve_indentation(trigger) else {
            return;
        };
        let primary = edits.iter().find(|edit| edit.cursor.get() == self.head());
        // The electric edit replaces buffer[start..cursor] with the
        // planned span. Un-record exactly the bytes of that replaced
        // span which this session typed (its longest recorded tail),
        // then record the planned landing: replay re-runs the key
        // through the same electric decision at the destination.
        let removed = primary.map_or(0, |edit| {
            let len = edit.cursor.get() - edit.start.get();
            let replaced = self
                .buf()
                .text()
                .byte_slice(edit.start.get()..edit.cursor.get());
            let Some(recording) = self.editing.insert_session.recording_insert.as_deref() else {
                return 0;
            };
            let recorded = recording.as_bytes();
            (0..=len.min(recorded.len()))
                .rev()
                .find(|&k| {
                    (0..k).all(|i| recorded[recorded.len() - k + i] == replaced.byte(len - k + i))
                })
                .unwrap_or(0)
        });
        if let (Some(recording), Some(edit)) =
            (&mut self.editing.insert_session.recording_insert, primary)
        {
            recording.truncate(recording.len() - removed);
            recording.push_str(&edit.text[..edit.landing]);
        }
        self.record_insert_key(key);
        self.apply_indentation(&edits);
        self.editing.places.last_insert_pos =
            Some((self.current(), LinePos::at(self.buf(), self.head())));
    }

    pub(crate) fn feed_insert(&mut self, key: Key) {
        if self.editing.insert_session.insert_keys.register {
            self.editing.insert_session.insert_keys.register = false;
            return match key {
                Key::Char('"') => self.insert_register(None),
                Key::Char(name) => self.insert_register(Some(name)),
                _ => self.world.message = "register insertion needs a register name".into(),
            };
        }
        // 0069 D05: a live snippet tabstop session owns Tab/Esc/etc.
        // first; printable keys fall through with the placeholder
        // replaced (see snippet.rs).
        if self.editing.insert_session.snippet.is_some() {
            use crate::world::snippet::SnippetKeyOutcome;
            match self.snippet_key(key) {
                SnippetKeyOutcome::Consumed => return,
                SnippetKeyOutcome::EndAndForward => {}
                SnippetKeyOutcome::PassThrough => {}
            }
        }
        use super::completion::KeyDisposition;
        match self.completion_key(key) {
            KeyDisposition::Requested
            | KeyDisposition::Navigated
            | KeyDisposition::Accepted
            | KeyDisposition::Dismissed => return,
            KeyDisposition::DismissAndForward | KeyDisposition::PassThrough => {}
        }
        // Structural changes are planned against one revision before any
        // cursor mutates. A deferred request retains the same ordered input.
        let trigger = match key {
            Key::Enter => Some(crate::world::structural_indent::Trigger::Enter),
            Key::Char(character @ ('}' | ']' | ')')) if self.closer_needs_alignment() => {
                strop_syntax::DelimiterKind::closing(character)
                    .map(crate::world::structural_indent::Trigger::Closer)
            }
            Key::Char(':') if self.label_needs_alignment() => {
                Some(crate::world::structural_indent::Trigger::Label)
            }
            _ => None,
        };
        if let Some(trigger) = trigger {
            return self.insert_structural(key, trigger);
        }
        if matches!(
            key,
            Key::Char(_)
                | Key::Tab
                | Key::Backspace
                | Key::Left
                | Key::Right
                | Key::Up
                | Key::Down
                | Key::CtrlW
                | Key::CtrlU
                | Key::CtrlT
                | Key::CtrlD
        ) {
            self.record_insert_key(key);
        }
        // gi remembers the insert caret; Esc leaves the final position behind.
        self.editing.places.last_insert_pos =
            Some((self.current(), LinePos::at(self.buf(), self.head())));
        if self.editing.insert_session.insert_keys.origin.is_none() {
            self.editing.insert_session.insert_keys.origin = Some(self.head());
        }
        match key {
            Key::CtrlC => self.feed_insert(Key::Esc),
            Key::CtrlW => crate::editor::insert::keys::insert_delete_back(self, keys::Back::Word),
            Key::CtrlU => crate::editor::insert::keys::insert_delete_back(self, keys::Back::Line),
            Key::CtrlT => crate::editor::insert::keys::insert_shift(self, true),
            Key::CtrlD => crate::editor::insert::keys::insert_shift(self, false),
            Key::CtrlO => crate::editor::insert::keys::insert_one_command(self),
            Key::CtrlL => self.world.needs_repaint = true, // desync recovery
            Key::CtrlX | Key::CtrlA | Key::CtrlSpace | Key::CtrlZ => {}
            Key::Backspace if self.editing.insert_session.insert_keys.replaced.is_some() => {
                crate::editor::insert::keys::replace_backspace(self)
            }
            Key::Char(c) if self.editing.insert_session.insert_keys.replaced.is_some() => {
                crate::editor::insert::keys::replace_typed(self, c)
            }
            Key::Esc => {
                let count = std::mem::replace(&mut self.editing.insert_session.insert_count, 1);
                if count > 1 {
                    let keys = self.editing.insert_session.insert_replay.clone().unwrap_or_default();
                    let open = self.editing.insert_session.insert_open.is_some();
                    for _ in 1..count {
                        if open {
                            self.replay_insert_key(Key::Enter);
                        }
                        for step in &keys {
                            self.replay_insert_step(step.clone());
                        }
                    }
                    self.replay_insert_key(Key::Esc);
                    return;
                }
                self.editing.insert_session.last_insert_replay = self.editing.insert_session.insert_replay.take().unwrap_or_default();
                self.world.mode = Mode::Normal;
                self.editing.insert_session.insert_keys.replaced = None;
                self.editing.insert_session.insert_keys.origin = None;
                self.apply_pending_diagnostics();
                self.set_head(self.head().saturating_sub(1));
                let extras: Vec<strop_core::selection::Selection> = self
                    .extra_selections()
                    .iter()
                    .map(|s| s.with_head(s.head.saturating_sub(1)))
                    .collect();
                self.sels_mut().set_extra_selections(extras);
                if let Some(rec) = self.editing.insert_session.recording_insert.take() {
                    if self.editing.insert_session.block_insert_state.is_some() {
                        self.block_replicate(&rec);
                    }
                    self.editing.repeat.dot.insert = Some(rec);
                } else {
                    self.editing.insert_session.insert_open = None;
                }
                self.clamp_cursor();
                self.merge_cursors();
                // the insert session is one undo unit
                if let Some(step) = self.editing.insert_session.insert_keys.step.take() {
                    self.close_step(step);
                }
            }
            Key::Backspace => {
                // cascade: every cursor deletes one char back, bottom-up
                // so positions never shift mid-batch (0013 §3)
                let mut positions = self.all_cursors();
                positions.sort_unstable();
                positions.dedup();
                positions.retain(|&p| p > 0); // cursors at 0 can't delete
                let edits: Vec<_> = positions
                    .iter()
                    .map(|&pos| {
                        let start = if self.buf().byte_at(pos - 1) == Some(b'\n')
                            && pos > 1
                            && self.buf().byte_at(pos - 2) == Some(b'\r')
                        {
                            pos - 2
                        } else {
                            self.buf().clamp_boundary(pos - 1)
                        };
                        crate::world::structural_indent::Edit {
                            cursor: strop_core::id::ByteOffset::new(pos),
                            start: strop_core::id::ByteOffset::new(start),
                            end: strop_core::id::ByteOffset::new(pos),
                            text: String::new(),
                            landing: 0,
                        }
                    })
                    .collect();
                let removed_chars = edits
                    .iter()
                    .find(|edit| edit.cursor.get() == self.head())
                    .map_or(0, |edit| {
                        self.buf()
                            .text()
                            .byte_slice(edit.start.get()..edit.end.get())
                            .len_chars()
                    });
                if !edits.is_empty() {
                    self.apply_indentation(&edits);
                    if let Some(rec) = &mut self.editing.insert_session.recording_insert {
                        for _ in 0..removed_chars {
                            rec.pop();
                        }
                    }
                }
            }
            Key::Enter => self.insert_structural(key, crate::world::structural_indent::Trigger::Enter),
            // vim's <Home>/<End>: the line's start and end; like an
            // arrow, the moved caret starts a new insert
            Key::Home => {
                self.editing.insert_session.insert_keys.origin = None;
                let start = self.buf().line_start(self.buf().line_of(self.head()));
                self.set_head(start);
            }
            Key::End => {
                self.editing.insert_session.insert_keys.origin = None;
                let end = self.buf().line_end(self.buf().line_of(self.head()));
                self.set_head(end);
            }
            // vim's <Del>: the character under each cursor (at a line's
            // end, the line break: the next line joins)
            Key::Delete => {
                let mut positions = self.all_cursors();
                positions.sort_unstable();
                positions.dedup();
                let len = self.buf().len_bytes();
                let edits: Vec<_> = positions
                    .iter()
                    .filter(|&&pos| pos < len)
                    .map(|&pos| {
                        let end = if self.buf().byte_at(pos) == Some(b'\r')
                            && self.buf().byte_at(pos + 1) == Some(b'\n')
                        {
                            pos + 2
                        } else {
                            self.buf().ceil_boundary(pos + 1)
                        };
                        crate::world::structural_indent::Edit {
                            cursor: strop_core::id::ByteOffset::new(pos),
                            start: strop_core::id::ByteOffset::new(pos),
                            end: strop_core::id::ByteOffset::new(end),
                            text: String::new(),
                            landing: 0,
                        }
                    })
                    .collect();
                if !edits.is_empty() {
                    self.apply_indentation(&edits);
                }
            }
            // arrows move in insert too (vim) — char-boundary honest. A
            // moved caret starts a new insert where it lands (vim's
            // start_arrow): the next key records a fresh origin.
            Key::Left => {
                self.editing.insert_session.insert_keys.origin = None;
                let start = self.buf().line_start(self.buf().line_of(self.head()));
                if self.head() > start {
                    self.set_head(self.buf().clamp_boundary(self.head() - 1));
                }
            }
            Key::Right => {
                self.editing.insert_session.insert_keys.origin = None;
                let end = self.buf().line_end(self.buf().line_of(self.head()));
                if self.head() < end {
                    self.set_head(self.buf().ceil_boundary(self.head() + 1));
                }
            }
            Key::Up | Key::Down => {
                self.editing.insert_session.insert_keys.origin = None;
                let line = self.buf().line_of(self.head());
                let target = if key == Key::Up {
                    line.saturating_sub(1)
                } else {
                    (line + 1).min(self.buf().len_lines().saturating_sub(1))
                };
                let col = self
                    .buf()
                    .col_of(self.head())
                    .min(self.buf().line_end(target) - self.buf().line_start(target));
                self.set_head(
                    self.buf()
                        .clamp_boundary(self.buf().line_start(target) + col),
                );
            }
            Key::CtrlR => self.editing.insert_session.insert_keys.register = true,
            Key::CtrlF
            | Key::CtrlB
            | Key::PageUp
            | Key::PageDown
            | Key::CtrlCaret
            | Key::CtrlV
            | Key::CtrlN
            | Key::CtrlP
            | Key::CtrlY
            | Key::CtrlE
            | Key::CtrlQ
            | Key::CtrlS
            | Key::Backtab
            // only a picker binds an Alt chord; none reaches a document
            | Key::Alt(_) => {}
            Key::Tab => {
                // vim: Tab inserts the indent unit — a tab or the
                // document's spaces (config indent_style; detection may
                // have resolved this buffer's own).
                let unit = self.cur_indent().units(1);
                let mut positions = self.all_cursors();
                positions.sort_unstable();
                positions.dedup();
                self.mirror_insert(&positions, &unit);
                if let Some(rec) = &mut self.editing.insert_session.recording_insert {
                    rec.push_str(&unit);
                }
            }
            Key::Char(c) => {
                let mut tmp = [0u8; 4];
                let encoded = c.encode_utf8(&mut tmp);
                let mut positions = self.all_cursors();
                positions.sort_unstable();
                positions.dedup(); // stacked cursors edit once
                self.mirror_insert(&positions, encoded);
                if let Some(rec) = &mut self.editing.insert_session.recording_insert {
                    rec.push(c);
                }
            }
        }
    }

    pub(crate) fn closer_needs_alignment(&self) -> bool {
        self.world.closer_needs_alignment()
    }

    pub(crate) fn label_needs_alignment(&self) -> bool {
        self.world.label_needs_alignment()
    }

    pub(crate) fn indentation_request(
        &self,
        trigger: crate::world::structural_indent::Trigger,
    ) -> Option<crate::world::structural_indent::Batch> {
        self.world.indentation_request(trigger)
    }

    pub(crate) fn snippet_selection_ranges(&self) -> crate::world::snippet::SnippetRanges {
        self.editing.insert_session.snippet.as_ref().map_or_else(
            || crate::world::snippet::SnippetRanges(None, Vec::new()),
            crate::world::snippet::SnippetSession::selection_ranges,
        )
    }

    pub(crate) fn snippet_map(&mut self, map: impl Fn(usize) -> usize) {
        if let Some(session) = self.editing.insert_session.snippet.as_mut() {
            session.remap_stops(map);
        }
    }

    pub(crate) fn snippet_key(&mut self, key: Key) -> crate::world::snippet::SnippetKeyOutcome {
        use crate::world::snippet::SnippetKeyOutcome;
        let Some(session) = self.editing.insert_session.snippet.as_mut() else {
            return SnippetKeyOutcome::EndAndForward;
        };
        match key {
            Key::Tab | Key::Backtab => {
                let next = if key == Key::Tab {
                    session.active + 1
                } else {
                    session.active.saturating_sub(1)
                };
                let beyond = session.order.len().saturating_sub(1);
                if (key == Key::Tab && session.active > beyond)
                    || (key == Key::Backtab && session.active == 0)
                {
                    return SnippetKeyOutcome::EndAndForward;
                }
                session.active = next.min(session.order.len() - 1);
                let final_stop =
                    session.order[session.active] == 0 && session.active == session.order.len() - 1;
                if final_stop {
                    let ranges = session.active_ranges();
                    self.editing.insert_session.snippet = None;
                    if let Some(&(start, _)) = ranges.first() {
                        self.sels_mut().collapse_primary(start);
                        self.sels_mut().set_extra_selections(Vec::new());
                    }
                    return SnippetKeyOutcome::EndAndForward;
                }
                session.select(&mut self.world);
                self.record_insert_key(key);
                SnippetKeyOutcome::Consumed
            }
            Key::Esc => {
                self.editing.insert_session.snippet = None;
                SnippetKeyOutcome::EndAndForward
            }
            Key::Char(_) | Key::Backspace | Key::Enter => {
                let mut non_empty: Vec<(usize, usize)> = session
                    .active_ranges()
                    .into_iter()
                    .filter(|(a, b)| a < b)
                    .collect();
                non_empty.sort_unstable();
                if !non_empty.is_empty() {
                    let edits: Vec<strop_core::Replacement> = non_empty
                        .iter()
                        .map(|&(start, end)| {
                            strop_core::Replacement::new(
                                strop_core::Range::charwise(start, end),
                                "",
                            )
                        })
                        .collect();
                    let _ = self.apply(self.current(), self.buf().revision(), edits, true);
                    let journal: Vec<(usize, usize, usize)> = non_empty
                        .iter()
                        .rev()
                        .map(|&(start, end)| (start, end, start))
                        .collect();
                    self.snippet_map(|offset| {
                        strop_kernel::editmap::map_through_edits(offset, &journal)
                    });
                    if let Some(session) = self.editing.insert_session.snippet.as_ref() {
                        let collapsed = session.active_ranges();
                        if let Some(&(first, _)) = collapsed.first() {
                            self.sels_mut().collapse_primary(first);
                            self.sels_mut()
                                .set_extras(collapsed.iter().skip(1).map(|&(start, _)| start));
                        }
                    }
                }
                SnippetKeyOutcome::PassThrough
            }
            _ => {
                self.editing.insert_session.snippet = None;
                SnippetKeyOutcome::EndAndForward
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_core::Buffer;

    #[test]
    fn dot_repeat_includes_insert_mode_tab() {
        let mut editor = Editor::new(Buffer::from_text("ab\ncd\n"));
        editor.world.config = crate::config::Config {
            indent_style: crate::config::IndentStyle::Tabs,
            ..Default::default()
        };
        editor.reresolve_indents();

        editor.feed_text("i");
        editor.feed(Key::Tab);
        editor.feed_text("Z");
        editor.feed(Key::Esc);
        assert_eq!(editor.buf().text().to_string(), "\tZab\ncd\n");

        editor.feed_text("j0.");
        assert_eq!(editor.buf().text().to_string(), "\tZab\n\tZcd\n");
        assert_eq!(editor.head(), editor.buf().line_start(1) + 1);
    }
}
