//! Picker openers and the shared Files/Buffers source.
use super::{Editor, Item, Kind, Payload, Picker, PickerGlue};
use std::path::PathBuf;
use strop_core::id::DocumentId;
use strop_picker::{ItemFacts, Listing, OpenRow};
use strop_workspace::ResourceLocation;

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
        let Some(mut glue) = self.picker.take() else {
            return;
        };
        if let Some(root) = &glue.file_root {
            self.populate_open(&mut glue.picker, root);
        }
        self.picker = Some(glue);
        self.request_picker_ranking();
    }

    pub(super) fn populate_open(&self, picker: &mut Picker, root: &ResourceLocation) {
        let files = picker.kind == Kind::Files;
        let current = self.current();
        let mut rows: Vec<(DocumentId, Item, OpenRow, Option<PathBuf>)> = Vec::new();
        let mut others = Vec::new();
        for &id in &self.mru {
            let Some(doc) = self.docs.get(id) else {
                continue;
            };
            let buf = doc.buf();
            let location = doc
                .file_target(&self.cwd)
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
            let (text, detail, phase) = if let Some(terminal) = self.terminal_document(id) {
                let (name, folder) = super::super::paint_view::terminal_parts(terminal);
                let phase = self
                    .terminal_phase(id)
                    .map(terminal_phase_label)
                    .unwrap_or_else(|| "unknown".into());
                let detail = if terminal.launch.filesystem.is_remote() {
                    format!("terminal in {}", terminal.launch.label())
                } else {
                    format!("terminal {folder}")
                };
                (name, Some(detail), Some(phase))
            } else if file {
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
                    doc.label(&self.cwd).into_owned(),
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
            self.picker_ranking.recent.ranked()
        } else {
            vec![]
        };
        let history = history.into_iter().filter_map(|path| {
            self.cwd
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

    /// The jumplist as a menu: older records newest-first, the current
    /// position marked, then newer records; dead documents are filtered.
    pub fn open_jumps_picker(&mut self) {
        let items = jump_items(self);
        self.set_picker(PickerGlue::diagnostics(Picker::new(
            Kind::Jumps,
            items,
            false,
        )));
    }
}

/// Older entries appear newest-first, followed by the selected stored entry,
/// the synthetic live row and newer entries nearest-first.
fn jump_items(editor: &Editor) -> Vec<Item> {
    let jumps = &editor.view().jumps;
    let selected = jumps.position.unwrap_or(jumps.entries.len());
    let mut items = Vec::new();
    for entry in jumps.entries[..selected].iter().rev() {
        items.extend(jump_row(editor, entry, "  "));
    }
    if let Some(entry) = jumps.entries.get(selected) {
        items.extend(jump_row(editor, entry, "  "));
    }
    items.extend(jump_row(editor, &editor.jump_record(), "> "));
    for entry in &jumps.entries[selected.saturating_add(1).min(jumps.entries.len())..] {
        items.extend(jump_row(editor, entry, "  "));
    }
    items
}

/// A jump's native path, not the label chosen for display.
fn document_path(
    document: &super::super::Document,
    cwd: &std::path::Path,
) -> Option<std::sync::Arc<str>> {
    if let Some(remote) = document.remote_metadata() {
        return Some(remote.file.to_string().into());
    }
    document.buf().path.as_ref().map(|path| {
        path.strip_prefix(cwd)
            .unwrap_or(path)
            .display()
            .to_string()
            .into()
    })
}

fn terminal_phase_label(phase: &strop_terminal::model::Phase) -> String {
    use strop_terminal::model::Phase;
    match phase {
        Phase::Starting => "starting".into(),
        Phase::Running => "running".into(),
        Phase::Closing => "closing".into(),
        Phase::Exited {
            code: Some(code),
            signal: None,
        } => format!("exited {code}"),
        Phase::Exited {
            code: None,
            signal: Some(signal),
        } => format!("killed {signal}"),
        Phase::Exited { .. } => "exited".into(),
        Phase::Failed(_) => "failed".into(),
    }
}

fn jump_row(
    editor: &Editor,
    record: &super::super::jumps::JumpRecord,
    marker: &str,
) -> Option<Item> {
    let doc = editor.docs.get(record.document)?;
    let name = doc.label(&editor.cwd);
    let offset = record.offset.min(doc.buf().len_bytes());
    let line = doc.buf().line_of(offset);
    let line_text: String = doc.buf().line_text(line);
    let shown: String = line_text.trim().chars().take(48).collect();
    let text = format!("{marker}{name}:{}  {shown}", line.saturating_add(1));
    let subject = u32::try_from(text.len().saturating_sub(shown.len())).ok()?
        ..u32::try_from(text.len()).ok()?;
    Some(Item {
        badge: None,
        text,
        payload: Payload::Jump {
            document: record.document,
            offset: record.offset,
        },
        facts: ItemFacts {
            path: document_path(doc, &editor.cwd),
            subject: Some(subject),
            ..ItemFacts::default()
        },
    })
}
