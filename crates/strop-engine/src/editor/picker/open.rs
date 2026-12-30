//! Picker openers and the shared Files/Buffers source.
use super::{Editor, Item, Kind, Payload, Picker, PickerGlue};
use std::path::PathBuf;
use strop_core::id::DocumentId;
use strop_core::workspace::ResourceLocation;
use strop_picker::{ItemFacts, Listing, OpenRow};

impl Editor {
    pub fn open_picker(&mut self, listing: Listing) {
        if listing == Listing::Search {
            self.open_search(false);
            return;
        }
        let mut picker = Picker::new(listing.kind(), Vec::new(), false);
        if listing == Listing::Buffers {
            self.populate_open(&mut picker, &self.current_workspace_root());
        }
        self.set_picker(PickerGlue::diagnostics(picker));
        if matches!(listing, Listing::Files | Listing::WorkspaceSymbols) {
            self.picker_input_changed();
        }
    }

    /// Files is rebuilt on walk-scope changes. Only the captured root, not
    /// a subsequent root selection, can join these documents to the walk.
    pub(super) fn refresh_open_files(&mut self) {
        let Some(mut glue) = self.picker.active.take() else {
            return;
        };
        if let Some(root) = &glue.file_root {
            self.populate_open(&mut glue.picker, root);
        }
        self.picker.active = Some(glue);
        self.request_picker_ranking();
    }

    pub(super) fn populate_open(&self, picker: &mut Picker, root: &ResourceLocation) {
        let files = picker.kind == Kind::Files;
        let current = self.current();
        let mut rows: Vec<(DocumentId, Item, OpenRow, Option<PathBuf>)> = Vec::new();
        let mut others = Vec::new();
        for &id in &self.world.mru {
            let Some(doc) = self.world.docs.get(id) else {
                continue;
            };
            let buf = doc.buf();
            let location = doc
                .file_target(&self.world.cwd)
                .and_then(|t| t.resource_location());
            let file = location.is_some() && doc.directory_metadata_ref().is_none();
            if files
                && (root.filesystem.is_remote()
                    || location
                        .as_ref()
                        .is_some_and(|l| l.filesystem != root.filesystem))
            {
                continue;
            }
            let relative = location
                .as_ref()
                .filter(|l| file && l.filesystem == root.filesystem)
                .and_then(|l| l.path.strip_prefix(&root.path).ok())
                .map(PathBuf::from);
            let (text, detail, phase) = if file {
                let path = relative
                    .as_deref()
                    .map(strop_picker::display_path)
                    .unwrap_or_else(|| doc.label(&root.path));
                (path.into_owned(), None, None)
            } else {
                let detail = if doc.directory_metadata_ref().is_some() {
                    "folder"
                } else if buf.name.is_none() {
                    "not saved anywhere yet"
                } else {
                    "buffer"
                };
                (
                    doc.label(&self.world.cwd).into_owned(),
                    Some(detail.to_owned()),
                    None,
                )
            };
            let facts = ItemFacts {
                path: file.then(|| text.as_str().into()),
                ..ItemFacts::default()
            };
            let item = Item {
                badge: None,
                text,
                payload: Payload::Buffer(id),
                facts,
            };
            let here = id == current;
            let group = if files && !file {
                &mut others
            } else {
                &mut rows
            };
            let row = OpenRow {
                line: buf.line_of(self.buffer_landing(id)).saturating_add(1),
                dirty: buf.is_dirty(),
                last: !here && (!files || file) && group.iter().all(|(doc, ..)| *doc == current),
                here,
                detail,
                phase,
            };
            group.push((id, item, row, relative));
        }
        let no_previous = !rows.iter().any(|(id, ..)| *id != current);
        // With only non-files ahead of the inventory, rest on the first file
        // instead. The current file always ranks below unvisited alternatives.
        picker.resting_row = if files && no_previous {
            others.iter().filter(|(id, ..)| *id != current).count()
        } else {
            0
        };
        rows.extend(others);
        picker.priors = self.open_priors(files, root, rows.iter().map(|r| r.0));
        picker.set_open_rows(
            rows.into_iter()
                .map(|(_, item, row, path)| (item, row, path)),
        );
    }

    fn open_priors(
        &self,
        files: bool,
        root: &ResourceLocation,
        open: impl Iterator<Item = DocumentId>,
    ) -> strop_picker::rank::Priors {
        let history = if files && !root.filesystem.is_remote() {
            self.picker.ranking.recent.ranked()
        } else {
            vec![]
        };
        let history = history.into_iter().filter_map(|path| {
            self.world
                .cwd
                .join(path)
                .strip_prefix(&root.path)
                .ok()
                .map(PathBuf::from)
        });
        strop_picker::rank::Priors::new(Some(self.current()), open, history)
    }

    pub(super) fn buffer_landing(&self, id: DocumentId) -> usize {
        if id == self.current() {
            return self.head();
        }
        self.view()
            .seen
            .iter()
            .find(|record| record.document == id)
            .or(self.doc(id).last_view.as_ref())
            .map_or(0, |r| r.offset.min(self.doc(id).buf().len_bytes()))
    }

    /// `space S` (0063 §2): every declaration in the opened scope —
    /// syntax-fallback tier now, language servers merge in as they
    /// warm up. The canonical query AST drives admission; ranking is
    /// local per keystroke.
    pub(crate) fn open_workspace_symbols(&mut self) {
        self.open_picker(Listing::WorkspaceSymbols);
    }

    /// Toggle between `Files` and `Buffers` (`Tab` in V2-02, #1190),
    /// preserving the current query text.
    pub(super) fn toggle_files_buffers_scope(&mut self) {
        let Some(glue) = self.picker.active.as_ref() else {
            return;
        };
        let target = match glue.picker.kind {
            Kind::Files => Listing::Buffers,
            Kind::Buffers => Listing::Files,
            _ => return,
        };
        let query = glue.picker.inputs.search.text().to_owned();
        self.open_picker(target);
        if !query.is_empty() {
            if let Some(glue) = &mut self.picker.active {
                glue.picker.inputs.search.insert_str(&query);
            }
            self.picker_input_changed();
        }
    }

    pub fn open_jumps_picker(&mut self) {
        self.set_picker(PickerGlue::diagnostics(self.jump_picker()));
    }
}
