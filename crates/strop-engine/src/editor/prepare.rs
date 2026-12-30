//! AR01/AR03: admitted view preparation and the prepared-view read model.
//!
//! The supported flow (0056 §4):
//!
//! ```text
//! input / source change / service result / viewport change
//!       -> admitted engine update ([`Editor::prepare_view`])
//!       -> prepared view + owned work requests
//!       -> readonly presentation query (the frontend's paint)
//! ```
//!
//! Preparation is idempotent: a stamp over every view-relevant input
//! (geometry, panes, revisions, picker state, hunk identity, git
//! discovery, config geometry inputs) skips viewport adjustment and work
//! admission when nothing meaningful changed. The externally keyed
//! admissions (git hunks, picker preview reads, visible-window analysis)
//! are each internally idempotent, so an unchanged repaint admits zero
//! worker tickets — [`AdmissionProbe`] is the instrument.
//!
//! Geometry is an explicit input owned by the view epoch: terminal cells
//! here, never pixels. Paint reads [`Editor::prepared_view`] and live
//! readonly engine state; it never admits work or mutates viewports.

use std::hash::{Hash, Hasher};

use crate::view::geometry::{preview_window_shifted, text_budget, PreparedPicker};
pub use crate::view::prepared::{PreparedPane, PreparedView, WindowBounds};
use crate::view::{CellRect, ViewGeometry};
use strop_core::id::{BufferRevision, DocumentId};

use super::{Editor, Mode, Surface};

mod diagnostics;
pub mod geometry;
#[cfg(test)]
mod picker_tests;

/// The identity of one accepted preparation: the generation bumps on
/// every meaningful state/geometry change, so a frontend holding an old
/// epoch knows its viewport facts are stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewEpoch {
    pub generation: u64,
    pub geometry: ViewGeometry,
}

pub use crate::effect::AdmissionProbe;
impl Editor {
    /// The current view epoch: the last accepted preparation's generation
    /// and geometry.
    pub fn view_epoch(&self) -> ViewEpoch {
        ViewEpoch {
            generation: self.view.view_generation,
            geometry: self.view.prepared.geometry,
        }
    }

    /// The published prepared view (AR03), borrowed per frame.
    pub fn prepared_view(&self) -> &PreparedView {
        &self.view.prepared
    }

    /// Worker-ticket admissions since startup (AR01 evidence; the
    /// `strop-dev bench` budgets read it too).
    pub fn admission_probe(&self) -> AdmissionProbe {
        self.scheduler.admitted
    }

    /// AR01: the admitted engine update that owns every preparation-side
    /// effect — hunk refresh, visible-analysis/preview admission and
    /// viewport/caret adjustment. The frontend calls this when input,
    /// source, service results or viewport geometry change, before the
    /// readonly paint. Idempotent for unchanged inputs: an equal stamp
    /// admits no tickets, launches no process and mutates no viewport.
    pub fn prepare_view(&mut self, geometry: ViewGeometry) -> ViewEpoch {
        let stamp = self.view_stamp(geometry);
        if Some(stamp) != self.view.frame_stamp {
            // Hunk refresh is externally keyed (HunkKey covers document,
            // revision, file, repo and git view) and its remaining inputs
            // — git discovery, source identity, remote completeness — are
            // stamped above, so a stamp change is exactly when it can
            // admit new work. Render-safe: pure checks and registration;
            // the diff itself runs on a worker.
            self.refresh_hunks();
            let placed = self
                .world
                .windows
                .tabs
                .layout
                .place(super::tabs::pane_area(self, geometry));
            let rects = placed.panes;
            let settled = self.adjust_active_viewport(&rects);
            // Visible-window analysis and pair admission for every pane,
            // after the viewport settled. Paint reads the same windows
            // back as pure cache hits.
            let panes: Vec<PreparedPane> = self
                .world
                .windows
                .panes
                .iter()
                .enumerate()
                .map(|(index, pane)| {
                    let content = self.pane_content_rect(pane.doc, rects[index]);
                    PreparedPane {
                        id: pane.id,
                        doc: pane.doc,
                        revision: self
                            .world
                            .docs
                            .get(pane.doc)
                            .map(|document| document.buf().revision())
                            .unwrap_or(BufferRevision::new(0)),
                        rect: rects[index],
                        budget: text_budget(content),
                        cursor: pane.sels.primary().head,
                        view_top: pane.view_top,
                        view_top_subrow: pane.view_top_subrow,
                        hscroll: pane.hscroll,
                        overlays: index == self.world.windows.active_pane,
                        bounds: WindowBounds::Complete, // refreshed below
                    }
                })
                .collect();
            for pane in &panes {
                self.admit_visible_work(pane);
            }
            let picker = self.prepare_picker(geometry);
            let undo = self.prepare_undo_browser(geometry);
            self.view.prepared = PreparedView {
                generation: self.view.view_generation,
                geometry,
                active_pane: self.world.windows.active_pane,
                panes,
                dividers: placed.dividers,
                picker,
                undo,
            };
            if settled {
                self.view.frame_stamp = Some(stamp);
                self.view.view_generation = self.view.view_generation.saturating_add(1);
                self.view.prepared.generation = self.view.view_generation;
            }
            // Not settled: the caret's line layout is still cold (the
            // bounded probe declines long cold lines). Preparation stays
            // pending — admission above is keyed, so the next frame
            // re-runs it once analysis has installed the line's layout,
            // converging exactly like the pre-AR01 every-frame clamp.
        }
        // Declared bounds reflect service results that land without a
        // stamp change (analysis completion, hunk publication) — refresh
        // them on every preparation pass.
        self.refresh_pane_bounds();
        // Diagnostics, like layout completions, can arrive without a new stamp.
        self.view.cursor_diagnostic = self.prepare_cursor_diagnostic();
        // The picker's reveal clamp and preview admission are externally
        // keyed (selection/rows, preview load keys) and internally
        // idempotent: they run on every preparation, as before.
        self.reveal_picker();
        self.view_epoch()
    }

    /// A folder pane (or a single-pane `[Shell Output]` buffer) reserves its
    /// top row for its non-editable chrome head line, shrinking text rows by one.
    fn pane_content_rect(&self, doc: DocumentId, rect: CellRect) -> CellRect {
        let has_head = self
            .world
            .docs
            .get(doc)
            .is_some_and(|document| document.directory_metadata_ref().is_some())
            || (self.world.windows.panes.len() == 1 && self.shell_output_meta(doc).is_some());
        if has_head && rect.width > 0 && rect.height > 0 {
            CellRect {
                y: rect.y.saturating_add(1),
                height: rect.height.saturating_sub(1),
                ..rect
            }
        } else {
            rect
        }
    }

    /// Active-pane viewport and terminal geometry own their exact pane
    /// rect. Pure state adjustment plus the keyed terminal resize.
    /// Returns false when the caret's horizontal probe declined (cold
    /// layout cache on a long line): the viewport is not yet provably
    /// revealing the caret, so preparation must stay pending.
    fn adjust_active_viewport(&mut self, rects: &[CellRect]) -> bool {
        let mut settled = true;
        for (index, rect) in rects.iter().enumerate() {
            let pane_doc = self.world.windows.panes[index].doc;
            let content = self.pane_content_rect(pane_doc, *rect);
            // Every pane shares document revisions, but only the active
            // pane's cursor drives scrolling. Clamp inactive origins too:
            // a shared-document shrink must not leave a split pointing
            // past EOF until it happens to regain focus.
            if content.height != 0 {
                if let Some(document) = self.world.docs.get(pane_doc) {
                    let content_rows = document.buf().last_content_line().saturating_add(1);
                    self.world.windows.panes[index].view_top = strop_kernel::viewport::clamp_top(
                        self.world.windows.panes[index].view_top,
                        usize::from(content.height),
                        content_rows,
                    );
                }
            }
            if index != self.world.windows.active_pane {
                continue;
            }
            let h = usize::from(content.height);
            if h == 0 {
                self.world.view_rows = 0;
            } else if self.world.config.wrap {
                self.world.view_rows = h;
                let budget = usize::from(text_budget(content).width);
                super::wrap::scroll_to_cursor(self, index, h, budget);
            } else {
                self.scroll_to_cursor(h);
            }
            if h != 0 && !self.world.config.wrap {
                // 0064 §1: clamp against the same reserved budget paint
                // draws into — the track column is never content.
                let budget = usize::from(text_budget(content).width);
                let line = self.buf().line_of(self.head());
                let width = budget.saturating_sub(self.row_inset(pane_doc, line, budget));
                if let Some(column) = self.text_cell(pane_doc, self.head()) {
                    self.view_mut().reveal_column(column, width);
                } else {
                    settled = false;
                }
            }
        }
        settled
    }

    /// Frame-preparation admission for one pane's visible window:
    /// analysis for the pane document plus its collection's projected
    /// sources, and the active pane's pair-match job. Paint serves the
    /// identical windows from cache.
    fn admit_visible_work(&mut self, pane: &PreparedPane) {
        let rows = usize::from(pane.budget.height);
        if rows == 0 || self.world.docs.get(pane.doc).is_none() {
            return;
        }
        let buf = &self.doc(pane.doc).buf();
        let (first_line, end_line) =
            strop_kernel::viewport::rows(pane.view_top, rows, buf.len_lines());
        let first = buf.line_start(first_line);
        let last = buf.line_end(end_line.saturating_sub(1));
        self.document_analysis(
            pane.doc,
            first,
            last,
            pane.hscroll.get(),
            usize::from(pane.budget.width),
        );
        let collection_rows: Vec<Option<super::CollectionRowInfo>> = (0..rows)
            .map(|row| self.collection_row_info(pane.doc, pane.view_top.saturating_add(row)))
            .collect();
        let mut windows: Vec<(DocumentId, usize, usize)> = Vec::new();
        for info in collection_rows.iter().flatten() {
            if let Some((source, start, end)) = info.source {
                if let Some((_, first, last)) = windows.iter_mut().find(|(doc, ..)| *doc == source)
                {
                    *first = (*first).min(start);
                    *last = (*last).max(end);
                } else {
                    windows.push((source, start, end));
                }
            }
        }
        for (source, first, last) in windows {
            self.document_analysis(
                source,
                first,
                last,
                pane.hscroll.get(),
                usize::from(pane.budget.width),
            );
        }
        if pane.overlays {
            let _ = self.pair_highlight(
                pane.doc,
                pane.cursor,
                matches!(self.world.mode, Mode::Insert),
            );
        }
    }

    /// Preparation-time scroll clamping for the open picker: the same
    /// results area paint uses, so the viewport matches what is about to
    /// be drawn.
    fn reveal_picker(&mut self) {
        let Some(prepared) = self.view.prepared.picker else {
            return;
        };
        let Some(glue) = self.picker.active.as_mut() else {
            return;
        };
        let list = prepared.layout.list;
        if list.width == 0
            || list.height == 0
            || glue.picker.kind == strop_picker::Kind::RemoteAddress
        {
            return;
        }
        let height = usize::from(list.height);
        if glue.picker.kind == strop_picker::Kind::Search {
            let visible = crate::view::results::visible_search_rows(&glue.picker, height);
            glue.picker.reveal_selected(visible);
        } else {
            glue.picker.scroll_top = crate::view::results::first_row(&glue.picker, height);
        }
        self.admit_preview(prepared.layout.preview_body());
    }

    /// AR01 admission for the picker preview: the mutable resolver
    /// requests the bounded read, then the visible window's syntax
    /// analysis is admitted with exactly the bounds paint will query.
    /// Paint reads only the cached twins, so without this the preview
    /// stays on `loading…` forever.
    fn admit_preview(&mut self, preview_area: Option<CellRect>) {
        let Some(preview_area) = preview_area else {
            return;
        };
        let Some((_, focus_line, source)) = self.picker_preview() else {
            return;
        };
        let visible = usize::from(preview_area.height);
        let shift = self.picker_preview_shift();
        let width = usize::from(preview_area.width);
        match source {
            super::PreviewSource::Buffer(document) => {
                let rope = self.doc(document).buf().snapshot();
                let window = preview_window_shifted(&rope, focus_line, visible, shift);
                self.document_analysis(
                    document,
                    rope.line_to_byte(window.start),
                    rope.line_to_byte(window.end),
                    0,
                    width,
                );
            }
            super::PreviewSource::Cached(path) => {
                let Some(entry) = self.view.previews.get(&path) else {
                    return;
                };
                let rope = entry.rope.clone();
                let window = preview_window_shifted(&rope, focus_line, visible, shift);
                self.preview_analysis(
                    &path,
                    rope.line_to_byte(window.start),
                    rope.line_to_byte(window.end),
                    width,
                );
            }
            _ => {}
        }
    }

    /// Declared bounds for one prepared pane, probed live: service
    /// results can land without a stamp change, so bounds refresh on
    /// every preparation pass.
    fn pane_bounds(&self, pane: &PreparedPane) -> WindowBounds {
        let Some(document) = self.world.docs.get(pane.doc) else {
            return WindowBounds::Error;
        };
        if pane.is_stale(document.buf().revision()) {
            return WindowBounds::Stale;
        }
        if self.window_analysis_pending(pane, document) {
            return WindowBounds::Loading;
        }
        WindowBounds::Complete
    }

    fn refresh_pane_bounds(&mut self) {
        // In-place, no per-frame allocation: PreparedPane is Copy, so the
        // probe borrows a value copy while the slot is written back.
        for index in 0..self.view.prepared.panes.len() {
            let pane = self.view.prepared.panes[index];
            let bounds = self.pane_bounds(&pane);
            self.view.prepared.panes[index].bounds = bounds;
        }
    }

    /// True when the pane's visible window needs analysis (guides, syntax
    /// or search) that is not decided yet — 0066 may paint an edit-mapped
    /// interim frame meanwhile, but the window's decorations are still in
    /// flight.
    fn window_analysis_pending(&self, pane: &PreparedPane, document: &super::Document) -> bool {
        let rows = usize::from(pane.budget.height);
        if rows == 0 {
            return false;
        }
        let last_line = pane
            .view_top
            .saturating_add(rows)
            .min(document.buf().len_lines());
        let first = document.buf().line_start(pane.view_top);
        let last = document.buf().line_end(last_line.saturating_sub(1));
        self.window_analysis_pending_for(
            pane.doc,
            first,
            last,
            pane.hscroll.get(),
            usize::from(pane.budget.width),
        )
    }

    /// Everything stamp-guarded preparation depends on: geometry, focus,
    /// per-pane view state, document revisions and source identity,
    /// picker selection, the published hunk generation, config geometry
    /// inputs, and every input `refresh_hunks` keys on (git discovery,
    /// repo identity, git view, remote window completeness). Equal
    /// stamps mean preparation is already done for exactly this
    /// presentation state.
    fn view_stamp(&self, geometry: ViewGeometry) -> u64 {
        let mut stamp = std::collections::hash_map::DefaultHasher::new();
        (geometry.columns, geometry.rows).hash(&mut stamp);
        self.world.windows.panes.len().hash(&mut stamp);
        self.world.windows.tabs.layout.hash(&mut stamp);
        (self.world.windows.tabs.count(), super::tabs::current(self)).hash(&mut stamp);
        self.world.windows.active_pane.hash(&mut stamp);
        self.world.focus_epoch.hash(&mut stamp);
        usize::from(matches!(self.world.mode, Mode::Insert)).hash(&mut stamp);
        self.world.config.tab_size.hash(&mut stamp);
        self.world.config.wrap.hash(&mut stamp);
        self.world.config.linebreak.hash(&mut stamp);
        self.world.config.breakindent.hash(&mut stamp);
        for pane in &self.world.windows.panes {
            (pane.doc.index(), pane.doc.generation()).hash(&mut stamp);
            let document = self.world.docs.get(pane.doc);
            document
                .map(|document| document.buf().revision().get())
                .unwrap_or(u64::MAX)
                .hash(&mut stamp);
            // Hunk-key inputs: a rebind/rename with an unchanged revision
            // still re-keys the gutter diff.
            document
                .map(|document| std::mem::discriminant(&document.source))
                .hash(&mut stamp);
            document
                .and_then(|document| document.buf().path.as_deref())
                .hash(&mut stamp);
            pane.sels.primary().head.hash(&mut stamp);
            pane.view_top.hash(&mut stamp);
            pane.view_top_subrow.hash(&mut stamp);
            pane.hscroll.get().hash(&mut stamp);
        }
        self.picker
            .active
            .as_ref()
            .map(|glue| {
                (
                    glue.id,
                    glue.picker.kind.title(),
                    glue.picker.inputs.replacement_visible,
                    glue.picker.inputs.search.text().is_empty(),
                    glue.picker.selected,
                    glue.picker.items.len(),
                    glue.picker.items.revision(),
                    glue.picker.rows.len(),
                    glue.picker.pinned_tail,
                )
            })
            .hash(&mut stamp);
        self.hunks().identity().hash(&mut stamp);
        // Git discovery and repository identity: the first hunk load is
        // admitted when discovery lands, not one edit later.
        self.git.context.is_some().hash(&mut stamp);
        if let Some(context) = &self.git.context {
            context.head_sha.hash(&mut stamp);
            context.repo.workdir().hash(&mut stamp);
        }
        self.git.view.get().hash(&mut stamp);
        // The search the analysis summarises: a request is keyed on it, so a search that changed
        // with the caret and revision unmoved (the pattern typed, then committed) must admit
        // its own window (#672: the search count that never came).
        self.current_search_query().ok().flatten().hash(&mut stamp);
        stamp.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_core::Buffer;

    fn geometry() -> ViewGeometry {
        ViewGeometry {
            columns: 60,
            rows: 10,
        }
    }

    /// A flash is read from the view state the pane overlays are built from: it
    /// shows while it is young and clears once its time has passed.
    #[test]
    fn a_flash_shows_in_the_view_and_then_clears() {
        let mut e = Editor::new(Buffer::from_text("alpha beta\n"));
        e.prepare_view(geometry());
        let range = strop_core::Range::charwise(0, 4);
        assert_eq!(e.flash_range(), None, "nothing flashed yet");
        e.flash(range);
        assert_eq!(e.flash_range(), Some(range), "a fresh flash is read");
        let view = crate::editor::paint_view::view(&e);
        assert_eq!(view.panes[0].overlays.flash, Some(range));
        drop(view);
        let mut tick = e.tape().now();
        tick.monotonic_ms += u64::try_from(crate::editor::FLASH_FOR.as_millis()).unwrap() + 1;
        e.tape().set_tick(tick).unwrap();
        assert_eq!(e.flash_range(), None, "an old flash is gone");
        let view = crate::editor::paint_view::view(&e);
        assert_eq!(view.panes[0].overlays.flash, None);
    }

    /// AR01: unchanged preparation admits zero tickets and moves nothing.
    #[test]
    fn unchanged_preparation_admits_zero_work() {
        let mut e = Editor::new(Buffer::from_text("fn main() {\n    let x = (1);\n}\n"));
        let first = e.prepare_view(geometry());
        assert_eq!(first.generation, 1, "the first preparation is accepted");
        e.wait_analysis();
        // Analysis completion lands without a stamped view change: the
        // next preparation is a pure no-op, epoch unchanged.
        assert_eq!(e.prepare_view(geometry()), first);
        e.wait_analysis();
        let probe = e.admission_probe();
        let (top, head) = (e.view().view_top, e.head());
        for _ in 0..8 {
            assert_eq!(e.prepare_view(geometry()), first);
        }
        assert_eq!(
            e.admission_probe(),
            probe,
            "zero tickets across unchanged preparations"
        );
        assert_eq!((e.view().view_top, e.head()), (top, head));
    }

    /// #672: the active search is part of what preparation is done for. A pattern that changed
    /// with the caret and the revision where they were is a new stamp, so its analysis (and the
    /// count the status row shows) is asked for.
    #[test]
    fn a_changed_search_is_a_new_stamp() {
        let mut e = Editor::new(Buffer::from_text("one needle two needles\n"));
        e.feed_text("/needl");
        let before = e.view_stamp(geometry());
        e.feed_text("es");
        assert_ne!(e.view_stamp(geometry()), before);
    }

    /// AR01/AR03: a geometry change is a new epoch; a stale prepared
    /// window reports Stale instead of acting.
    #[test]
    fn geometry_and_revision_changes_rekey_the_prepared_view() {
        let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
        let epoch = e.prepare_view(geometry());
        let resized = e.prepare_view(ViewGeometry {
            columns: 30,
            rows: 6,
        });
        assert!(resized.generation > epoch.generation);
        assert_eq!(resized.geometry.rows, 6);
        let doc = e.current();
        let prepared_revision = e.prepared_view().panes[0].revision;
        e.feed_text("x");
        let live = e.document(doc).map(|d| d.buf().revision()).unwrap();
        assert!(
            e.prepared_view().panes[0].is_stale(live),
            "an edit without preparation leaves the prepared window stale"
        );
        assert_eq!(e.prepared_view().panes[0].revision, prepared_revision);
        let reprepared = e.prepare_view(ViewGeometry {
            columns: 30,
            rows: 6,
        });
        assert!(reprepared.generation > resized.generation);
        assert!(!e.prepared_view().panes[0].is_stale(live));
    }

    /// AR03: bounds distinguish complete/loading — a syntax-backed buffer
    /// reports Loading until the admitted analysis lands, then Complete.
    #[test]
    fn pane_bounds_distinguish_loading_from_complete() {
        // Plain text (`language: None`) routes viewport guides/layouts through AnalysisWorker,
        // so its first paint precedes worker completion (`Loading` -> `Complete`).
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("probe.txt");
        std::fs::write(&path, "    one\n    two\n").unwrap();
        let mut e = Editor::new(Buffer::from_text(""));
        e.open_fixture(&path).unwrap();
        e.prepare_view(geometry());
        let initial = e.prepared_view().panes[0].bounds;
        e.wait_analysis();
        e.prepare_view(geometry());
        let settled = e.prepared_view().panes[0].bounds;
        assert_eq!(settled, WindowBounds::Complete);
        assert_eq!(
            initial,
            WindowBounds::Loading,
            "the first paint precedes the analysis the wait below admits"
        );
    }
}
