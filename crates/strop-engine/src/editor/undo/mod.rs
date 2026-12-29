//! The undo-tree browser (`Space u`): the buffer's history tree as a
//! real readonly buffer (0001 §4) paired with an A2 list-with-preview view.
//! Enter restores the revision under the cursor; q closes. The tree itself
//! lives in `strop_core::history::History`.

mod diff;

use crate::view::geometry::{prepare_undo, ListLayout};
use crate::view::{UndoDiffPreview, UndoView, ViewGeometry};
use strop_core::frontend_input::{Key, MouseButton, MouseEvent, MouseKind, Wheel};
use strop_core::history::RevisionRow;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::{Buffer, Range};

use super::transact::{Change, Committed, Origin, Travel};
use super::Editor;

/// Live browser state: which buffer is the browser, which buffer it
/// describes, the captured revision rows, list scroll, and cached preview.
pub(crate) struct UndoBrowser {
    pub browser: DocumentId,
    pub origin: DocumentId,
    pub origin_label: String,
    pub origin_authority: Option<String>,
    /// Revision rows newest-first; browser line `i` maps to `rows[i]`.
    pub rows: Vec<RevisionRow>,
    pub scroll_top: usize,
    pub preview: Option<(usize, BufferRevision, UndoDiffPreview)>,
}

impl UndoBrowser {
    fn selected_line(&self, browser_buf: &Buffer, head: usize) -> usize {
        browser_buf
            .line_of(head)
            .min(self.rows.len().saturating_sub(1))
    }

    fn reveal(&mut self, selected: usize, height: usize) {
        if height == 0 {
            self.scroll_top = 0;
            return;
        }
        if selected < self.scroll_top {
            self.scroll_top = selected;
        } else if selected >= self.scroll_top.saturating_add(height) {
            self.scroll_top = selected.saturating_add(1).saturating_sub(height);
        }
        let max_top = self.rows.len().saturating_sub(height);
        if self.scroll_top > max_top {
            self.scroll_top = max_top;
        }
    }
}

impl Editor {
    /// `Space u`: open the undo tree of the current buffer.
    pub(crate) fn open_undo_tree(&mut self) {
        if self.buf().readonly {
            self.world.message = "undo tree: not available in a readonly buffer".into();
            return;
        }
        self.cancel_cmdline();
        let rows = self.buf().history().tree_rows(self.buf().text());
        if rows.is_empty() {
            self.world.message = "undo tree: undo history is empty".into();
            return;
        }
        let origin = self.current();
        let (origin_label, origin_authority) = self.undo_origin_identity();
        let now = u64::try_from(self.world.tape.now().unix_seconds).unwrap_or(0);
        let mut text = String::new();
        for row in &rows {
            let dist = match row.at {
                Some(at) => format!(
                    "{} · {}",
                    row.distance.label(),
                    strop_core::history::age(now, at)
                ),
                None => row.distance.label(),
            };
            text.push_str(&format!(
                "#{}  {dist}  {}  line {}\n",
                row.index, row.summary, row.line
            ));
        }
        let landing = rows.iter().position(|r| r.is_current).unwrap_or(0);
        let preview = rows.get(landing).map(|row| {
            let rev = self.doc(origin).buf().revision();
            (
                landing,
                rev,
                diff::preview(self.doc(origin).buf(), row.index, row.is_current),
            )
        });
        let mut buf = Buffer::from_text(&text);
        // Document::output imposes the typed readonly policy.
        buf.name = Some("undo tree".into());
        if self.open_temporary_output(buf).is_none() {
            return; // message set; the browser must not bind another document
        }
        self.set_head(self.buf().line_start(landing));
        self.editing.places.undo_browser = Some(UndoBrowser {
            browser: self.current(),
            origin,
            origin_label,
            origin_authority,
            rows,
            scroll_top: 0,
            preview,
        });
    }

    fn undo_origin_identity(&self) -> (String, Option<String>) {
        if let Some(file) = self.remote_file() {
            return (
                strop_core::workspace::directory::display_path(file.path()),
                Some(format!("ssh:{}", file.endpoint().host())),
            );
        }
        let Some(path) = self.buf().path.as_deref() else {
            let name = self.buf().name.as_deref().unwrap_or("[scratch]").to_owned();
            return (name, None);
        };
        let root = self
            .workspace_root_path(&strop_core::workspace::Filesystem::Local, path)
            .unwrap_or(self.cwd());
        let relative = path
            .strip_prefix(root)
            .ok()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(path);
        (
            strop_core::workspace::directory::display_path(relative),
            None,
        )
    }

    /// True while the undo tree browser is the active, visible surface.
    pub(crate) fn undo_browser_active(&self) -> bool {
        !self.picker_open()
            && self.editing.places.undo_browser.as_ref().is_some_and(|ub| {
                ub.browser == self.current()
                    && self
                        .world
                        .docs
                        .get(ub.browser)
                        .is_some_and(|d| d.buf().name.as_deref() == Some("undo tree"))
            })
    }

    /// Prepare the undo browser's A2 layout, list scroll and cached preview.
    pub(crate) fn prepare_undo_browser(&mut self, geometry: ViewGeometry) -> Option<ListLayout> {
        if !self.undo_browser_active() {
            return None;
        }
        let head = self.head();
        let (origin, selected, rows_len, row_target, cached_ok) = {
            let ub = self.editing.places.undo_browser.as_ref()?;
            let browser_buf = self.world.docs.get(ub.browser)?.buf();
            let selected = ub.selected_line(browser_buf, head);
            let origin_rev = self.world.docs.get(ub.origin).map(|d| d.buf().revision());
            let cached_ok = origin_rev.is_some_and(|rev| {
                ub.preview
                    .as_ref()
                    .is_some_and(|(s, r, _)| *s == selected && *r == rev)
            });
            let row_target = ub.rows.get(selected).map(|r| (r.index, r.is_current));
            (ub.origin, selected, ub.rows.len(), row_target, cached_ok)
        };
        let layout = prepare_undo(rows_len, geometry);
        if let Some(ub) = self.editing.places.undo_browser.as_mut() {
            ub.reveal(selected, usize::from(layout.list.height));
        }
        if !cached_ok && layout.preview.is_some() {
            if let (Some(doc), Some((rev_idx, is_current))) =
                (self.world.docs.get(origin), row_target)
            {
                let preview = diff::preview(doc.buf(), rev_idx, is_current);
                let origin_rev = doc.buf().revision();
                if let Some(ub) = self.editing.places.undo_browser.as_mut() {
                    ub.preview = Some((selected, origin_rev, preview));
                }
            }
        }
        Some(layout)
    }

    /// The undo browser as a paint value, when active in the focused pane.
    pub(crate) fn undo_view(&self) -> Option<UndoView> {
        if !self.undo_browser_active() {
            return None;
        }
        let ub = self.editing.places.undo_browser.as_ref()?;
        let browser_buf = self.world.docs.get(ub.browser)?.buf();
        let selected = ub.selected_line(browser_buf, self.head());
        let layout = self
            .prepared_view()
            .undo
            .unwrap_or_else(|| prepare_undo(ub.rows.len(), self.view_epoch().geometry));
        let preview = layout.preview.and_then(|_| {
            ub.preview
                .as_ref()
                .filter(|(s, _, _)| *s == selected)
                .map(|(_, _, preview)| preview.clone())
        });
        Some(UndoView {
            origin_label: ub.origin_label.clone(),
            origin_authority: ub.origin_authority.clone(),
            rows: ub.rows.clone(),
            selected,
            scroll_top: ub.scroll_top,
            layout,
            preview,
        })
    }

    /// Enter in the browser: restore the row's revision into the origin
    /// buffer, then close back to it.
    fn undo_tree_jump(&mut self) {
        let Some(ub) = &self.editing.places.undo_browser else {
            return;
        };
        let line = self.buf().line_of(self.head());
        let Some(row) = ub.rows.get(line) else {
            return;
        };
        let (rev, browser, origin) = (row.index, ub.browser, ub.origin);
        if self.world.docs.get(origin).is_none() {
            self.world.message = "undo origin is closed".into();
            return;
        }
        if self.doc(origin).buf().history().committed_position() == Some(rev) {
            self.editing.places.undo_browser = None;
            self.view_mut().doc = browser;
            self.close_buffer(true);
            self.view_mut().doc = origin;
            self.world.message = format!("already at revision {rev}");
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
                self.world.message = error.to_string();
                return;
            }
        };
        self.editing.places.undo_browser = None;
        self.view_mut().doc = browser;
        self.close_buffer(true); // browser closes; origin keeps its id
        self.view_mut().doc = origin;
        let at = moved.start.get();
        self.set_head(self.buf().clamp_boundary(at.min(self.buf().len_bytes())));
        self.clamp_cursor();
        self.flash(Range::charwise(self.head(), self.head()));
        self.world.message = format!("restored revision {rev} — u to walk back");
    }

    /// Browser key intercept: Enter restores; everything else falls
    /// through to the readonly-surface motions. Returns true when the
    /// browser consumed the key.
    pub(crate) fn feed_undo_browser(&mut self, key: Key) -> bool {
        let Some(ub) = &self.editing.places.undo_browser else {
            return false;
        };
        // stale state guard: the browser buffer must still be current
        let alive = self
            .world
            .docs
            .get(ub.browser)
            .is_some_and(|d| d.buf().name.as_deref() == Some("undo tree"));
        if !alive {
            self.editing.places.undo_browser = None;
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

    /// Mouse hit-testing against the prepared A2 list layout (`LIST-3`).
    pub(crate) fn mouse_undo_browser(&mut self, event: MouseEvent) -> bool {
        if !self.undo_browser_active() {
            return false;
        }
        let Some(layout) = self.prepared_view().undo else {
            return true;
        };
        let Some(ub) = self.editing.places.undo_browser.as_ref() else {
            return false;
        };
        let (rows_len, scroll_top) = (ub.rows.len(), ub.scroll_top);
        match event.kind {
            MouseKind::Press(MouseButton::Left) => {
                let list = layout.list;
                if event.row >= list.y && event.row < list.y.saturating_add(list.height) {
                    let row =
                        scroll_top.saturating_add(usize::from(event.row.saturating_sub(list.y)));
                    if row < rows_len {
                        let start = self.buf().line_start(row);
                        self.set_head(start);
                        if event.clicks >= 2 {
                            self.undo_tree_jump();
                        }
                    }
                }
            }
            MouseKind::Wheel(Wheel::Up) => {
                let line = self.buf().line_of(self.head()).saturating_sub(1);
                self.set_head(self.buf().line_start(line));
            }
            MouseKind::Wheel(Wheel::Down) => {
                let line = self
                    .buf()
                    .line_of(self.head())
                    .saturating_add(1)
                    .min(rows_len.saturating_sub(1));
                self.set_head(self.buf().line_start(line));
            }
            MouseKind::Press(MouseButton::Middle | MouseButton::Right)
            | MouseKind::Drag(_)
            | MouseKind::Release(_)
            | MouseKind::Wheel(Wheel::Left | Wheel::Right) => {}
        }
        true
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
            Ok(_) => self.world.message = "already at oldest change".into(),
            Err(error) => self.world.message = error.to_string(),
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
            Ok(_) => self.world.message = "nothing to redo".into(),
            Err(error) => self.world.message = error.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_core::history::Distance;
    use strop_core::trace::replay::Tick;
    use strop_core::Buffer;

    fn set_unix(e: &Editor, unix_seconds: i64) {
        let mut tick = e.tape().now();
        tick.unix_seconds = unix_seconds;
        e.tape().set_tick(tick).unwrap();
    }

    #[test]
    fn browser_lists_tree_and_restores_branch() {
        let mut e = Editor::new(Buffer::from_text("a\n"));
        e.feed_text("ob\x1b"); // revision 1: append line "b"
        e.feed_text("u");
        e.feed_text("oc\x1b"); // revision 2: fork — append line "c"
        e.feed_text(" u");
        let br = e
            .editing
            .places
            .undo_browser
            .as_ref()
            .expect("browser open");
        assert_eq!(e.buf().name.as_deref(), Some("undo tree"));
        assert_eq!(br.rows.len(), 2);
        assert_eq!(br.rows[0].distance, Distance::Here);
        assert_eq!(br.rows[1].distance, Distance::Side);
        // cursor starts on the current revision (#2, the "c" branch)
        e.feed_text("j"); // down to revision 1 (the "b" branch)
        e.feed(Key::Enter);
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
        assert!(e.editing.places.undo_browser.is_some());
        e.feed_text("q");
        assert_eq!(e.buf().name.as_deref(), None);
        assert_eq!(e.buf().text().to_string(), "a\nb\n");
    }

    #[test]
    fn history_travel_does_not_alter_revision_timestamps() {
        let mut e = Editor::new(Buffer::from_text("base\n"));
        set_unix(&e, 1_700_000_100);
        e.feed_text("oone\x1b");
        set_unix(&e, 1_700_000_200);
        e.feed_text("otwo\x1b");

        let before: Vec<_> = e
            .buf()
            .history()
            .tree_rows(e.buf().text())
            .into_iter()
            .map(|r| (r.index, r.at))
            .collect();
        assert_eq!(
            before,
            vec![(2, Some(1_700_000_200)), (1, Some(1_700_000_100))]
        );

        // Advance clock and travel with undo, redo, and undo browser jump
        set_unix(&e, 1_700_009_999);
        e.feed_text("u");
        e.feed(Key::CtrlR);
        e.feed_text(" uj");
        e.feed(Key::Enter);

        let after: Vec<_> = e
            .buf()
            .history()
            .tree_rows(e.buf().text())
            .into_iter()
            .map(|r| (r.index, r.at))
            .collect();
        assert_eq!(after, before);
    }

    #[test]
    fn clock_going_backwards_preserves_tree_order_and_ages_safely() {
        let mut e = Editor::new(Buffer::from_text("base\n"));
        e.tape()
            .set_tick(Tick {
                monotonic_ms: 1,
                unix_seconds: 1_700_005_000,
            })
            .unwrap();
        e.feed_text("ofirst\x1b");
        e.tape()
            .set_tick(Tick {
                monotonic_ms: 2,
                unix_seconds: 1_700_001_000,
            })
            .unwrap();
        e.feed_text("osecond\x1b");

        let rows = e.buf().history().tree_rows(e.buf().text());
        assert_eq!(rows[0].index, 2);
        assert_eq!(rows[0].distance, Distance::Here);
        assert_eq!(rows[0].at, Some(1_700_001_000));
        assert_eq!(rows[1].index, 1);
        assert_eq!(rows[1].distance, Distance::Undos(1));
        assert_eq!(rows[1].at, Some(1_700_005_000));

        // Open browser while clock is still behind rev #1: rev #1 is in the future → "just now"
        e.feed_text(" u");
        assert!(e.buf().line_text(1).contains("1 undo · just now"));
    }

    #[test]
    fn diff_preview_never_mutates_origin_buffer() {
        let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
        let origin = e.current();
        e.feed_text("2Gdd");
        let rev_before = e.doc(origin).buf().revision();
        let text_before = e.doc(origin).buf().text().to_string();
        e.feed_text(" u");
        e.prepare_view(ViewGeometry {
            columns: 100,
            rows: 30,
        });
        let view = e.undo_view().expect("undo view active");
        assert_eq!(view.rows.len(), 1);
        assert!(view.preview.as_ref().unwrap().is_current);
        assert_eq!(e.doc(origin).buf().revision(), rev_before);
        assert_eq!(e.doc(origin).buf().text().to_string(), text_before);
    }
}
