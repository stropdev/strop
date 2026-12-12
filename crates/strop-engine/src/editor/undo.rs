//! The undo-tree browser (`Space u`): the buffer's history tree as a
//! real readonly buffer (0001 §4). Enter restores the revision under
//! the cursor; q closes. State is just the line→revision mapping —
//! the tree itself lives in `strop_core::history::History`.

use strop_core::{Buffer, Range};

use super::transact::{Change, Committed, Origin, Travel};
use super::Editor;
use strop_core::frontend_input::Key;

/// Live browser state: which buffer is the browser, which buffer it
/// describes, and the revision index per text row (after the header).
pub(crate) struct UndoBrowser {
    pub browser: strop_core::id::DocumentId,
    pub origin: strop_core::id::DocumentId,
    /// revision index per browser line (line 0 is the header).
    pub row_rev: Vec<Option<usize>>,
}

impl Editor {
    /// `Space u`: open the undo tree of the current buffer.
    pub(crate) fn open_undo_tree(&mut self) {
        if self.buf().readonly {
            self.message = "undo tree: not available in a readonly buffer".into();
            return;
        }
        self.cancel_cmdline();
        let rows = self.buf().history().tree_rows();
        if rows.is_empty() {
            self.message = "undo tree: undo history is empty".into();
            return;
        }
        let origin = self.current();
        let name = self
            .buf()
            .path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "[scratch]".into());
        let mut text = format!("undo tree — {name}   (enter: restore · q: close)\n");
        let mut row_rev = vec![None];
        for r in &rows {
            let indent = "  ".repeat(r.depth.saturating_sub(1));
            let cur = if r.is_current { " ← current" } else { "" };
            let branch = if r.branches { "⑂ " } else { "" };
            text.push_str(&format!("{}* {}#{}{cur}\n", indent, branch, r.index));
            row_rev.push(Some(r.index));
        }
        let mut buf = Buffer::from_text(&text);
        // Document::output imposes the typed readonly policy.
        buf.name = Some("undo tree".into());
        if self.open_temporary_output(buf).is_none() {
            return; // message set; the browser must not bind another document
        }
        // land on the current revision's row
        if let Some(line) = rows.iter().position(|r| r.is_current) {
            self.set_head(self.buf().line_start(line + 1));
        }
        self.places.undo_browser = Some(UndoBrowser {
            browser: self.current(),
            origin,
            row_rev,
        });
    }

    /// Enter in the browser: restore the row's revision into the origin
    /// buffer, then close back to it.
    fn undo_tree_jump(&mut self) {
        let Some(ub) = &self.places.undo_browser else {
            return;
        };
        let line = self.buf().line_of(self.head());
        let Some(Some(rev)) = ub.row_rev.get(line).copied() else {
            return;
        };
        let (browser, origin) = (ub.browser, ub.origin);
        if self.docs.get(origin).is_none() {
            self.message = "undo origin is closed".into();
            return;
        }
        let base = self.doc(origin).buf().revision();
        let moved = match self.transact(
            origin,
            base,
            Change::Travel(Travel::Jump(rev)),
            Origin::History,
        ) {
            Ok(Committed {
                moved: Some(moved), ..
            }) => moved,
            Ok(_) => return,
            Err(error) => {
                self.message = error.to_string();
                return;
            }
        };
        self.places.undo_browser = None;
        self.view_mut().doc = browser;
        self.close_buffer(true); // browser closes; origin keeps its id
        self.view_mut().doc = origin;
        let at = moved.start.get();
        self.set_head(self.buf().clamp_boundary(at.min(self.buf().len_bytes())));
        self.clamp_cursor();
        self.flash(Range::charwise(self.head(), self.head()));
        self.message = format!("restored revision {rev} — u to walk back");
    }

    /// Browser key intercept: Enter restores; everything else falls
    /// through to the readonly-surface motions. Returns true when the
    /// browser consumed the key.
    pub(crate) fn feed_undo_browser(&mut self, key: Key) -> bool {
        let Some(ub) = &self.places.undo_browser else {
            return false;
        };
        // stale state guard: the browser buffer must still be current
        let alive = self
            .docs
            .get(ub.browser)
            .is_some_and(|d| d.buf().name.as_deref() == Some("undo tree"));
        if !alive {
            self.places.undo_browser = None;
            return false;
        }
        if self.current() != ub.browser {
            return false;
        }
        if key == Key::Enter {
            self.undo_tree_jump();
            return true;
        }
        false
    }
}

impl Editor {
    /// `u`: undo one revision. Readonly buffers never record and refuse
    /// through the normal mutation boundary.
    pub(crate) fn undo(&mut self) {
        let (document, base) = (self.current(), self.buf().revision());
        match self.transact(
            document,
            base,
            Change::Travel(Travel::Undo),
            Origin::History,
        ) {
            Ok(Committed {
                moved: Some(moved), ..
            }) => {
                // Lines undone off the end leave the cursor on the last
                // line, never on the phantom past a trailing newline.
                let last = self.buf().line_start(self.buf().last_content_line());
                let start = moved.start.get();
                self.set_head(if start >= self.buf().len_bytes() {
                    last.min(start)
                } else {
                    start
                });
                self.reland_extras();
                self.clamp_cursor();
                let undone = self.buf().history().undone();
                self.restore_step_selections(undone, true);
                self.flash(Range::charwise(self.head(), self.head()));
            }
            Ok(_) => self.message = "already at oldest change".into(),
            Err(error) => self.message = error.to_string(),
        }
    }

    /// Every selection re-lands inside the text after undo/redo (0049
    /// §7.4): positions clamp to the restored length and char
    /// boundaries, anchors and direction survive.
    fn reland_extras(&mut self) {
        let len = self.buf().len_bytes();
        let extras: Vec<strop_core::selection::Selection> = self
            .extra_selections()
            .iter()
            .map(|s| strop_core::selection::Selection {
                anchor: self.buf().clamp_boundary(s.anchor.min(len)),
                head: self.buf().clamp_boundary(s.head.min(len)),
            })
            .collect();
        self.sels_mut().set_extra_selections(extras);
    }

    /// After `u` (`undo`) or `Ctrl-R` over a step that began or ended with
    /// several selections: the selections it began from, or those it left,
    /// each a cursor at its start (many-selections RFC §2). A step with one
    /// selection on that side keeps Vim's landing.
    fn restore_step_selections(&mut self, revision: Option<usize>, undo: bool) {
        let Some(set) = revision
            .and_then(|revision| self.buf().history().selections(revision))
            .map(|(before, after)| if undo { before } else { after })
            .filter(|set| set.count() > 1)
            .cloned()
        else {
            return;
        };
        let len = self.buf().len_bytes();
        let caret = |editor: &Self, selection: strop_core::selection::Selection| {
            editor.clamp_pos(editor.buf().clamp_boundary(selection.range().0.min(len)))
        };
        let primary = caret(self, set.primary());
        let extras: Vec<usize> = set
            .extra_heads()
            .iter()
            .map(|selection| caret(self, *selection))
            .collect();
        self.sels_mut().collapse_primary(primary);
        self.sels_mut().set_extras(extras);
    }

    /// `ctrl-r`: redo along the last-visited branch. Readonly buffers
    /// refuse through the normal mutation boundary.
    pub(crate) fn redo(&mut self) {
        let (document, base) = (self.current(), self.buf().revision());
        match self.transact(
            document,
            base,
            Change::Travel(Travel::Redo),
            Origin::History,
        ) {
            Ok(Committed {
                moved: Some(moved), ..
            }) => {
                self.set_head(moved.end.get());
                self.reland_extras();
                self.clamp_cursor();
                let redone = self.buf().history().committed_position();
                self.restore_step_selections(redone, false);
                self.flash(Range::charwise(self.head(), self.head()));
            }
            Ok(_) => self.message = "nothing to redo".into(),
            Err(error) => self.message = error.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_core::Buffer;

    #[test]
    fn browser_lists_tree_and_restores_branch() {
        let mut e = Editor::new(Buffer::from_text("a\n"));
        e.feed_text("ob\x1b"); // revision 1: append line "b"
        e.feed_text("u");
        e.feed_text("oc\x1b"); // revision 2: fork — append line "c"
        e.feed_text(" u");
        let br = e.places.undo_browser.as_ref().expect("browser open");
        assert_eq!(e.buf().name.as_deref(), Some("undo tree"));
        assert_eq!(br.row_rev.len(), 3); // header + 2 revisions
                                         // cursor starts on the current revision (#2, the "c" branch)
        e.feed_text("j"); // down to revision 1 (the "b" branch)
        e.feed(strop_core::frontend_input::Key::Enter);
        assert_eq!(e.buf().name.as_deref(), None, "back on the file");
        assert_eq!(e.buf().text().to_string(), "a\nb\n");
        // and the restored state keeps its history: u walks back to "a"
        e.feed_text("u");
        assert_eq!(e.buf().text().to_string(), "a\n");
    }

    #[test]
    fn browser_q_closes_back_to_origin() {
        let mut e = Editor::new(Buffer::from_text("a\n"));
        e.feed_text("ob\x1b");
        e.feed_text(" u");
        assert!(e.places.undo_browser.is_some());
        e.feed_text("q");
        assert_eq!(e.buf().name.as_deref(), None);
        assert_eq!(e.buf().text().to_string(), "a\nb\n");
    }
}
