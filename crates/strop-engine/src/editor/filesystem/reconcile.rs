use super::super::DocumentSource;
use super::*;
use strop_core::workspace::{Filesystem, Observation};
fn intersects(left: &ResourceLocation, right: &ResourceLocation) -> bool {
    left.filesystem == right.filesystem
        && (left.path.starts_with(&right.path) || right.path.starts_with(&left.path))
}
fn relocates(kind: OperationKind) -> bool {
    matches!(
        kind,
        OperationKind::Rename
            | OperationKind::Trash
            | OperationKind::Remove
            | OperationKind::Restore
    )
}

fn resource_available(
    editor: &Editor,
    location: &ResourceLocation,
    local_write_pending: bool,
) -> Result<(), String> {
    if location.filesystem == Filesystem::Local && local_write_pending {
        return Err(
            "local save/save-as is still in progress; wait before preparing filesystem mutations"
                .into(),
        );
    }
    if editor.files.filesystem.blocks(location) {
        return Err(format!(
            "a change to {} is still being applied or checked",
            location.label()
        ));
    }
    let open_pending = editor.files.io.open.values().any(|key| {
        key.path
            .resource_location()
            .is_some_and(|opened| intersects(&opened, location))
    });
    if open_pending {
        return Err(format!(
            "an open/refresh is still pending for {}",
            location.label()
        ));
    }
    Ok(())
}

/// The cwd and state directory anchor the running editor; neither may move.
fn anchors_stay(editor: &Editor, intent: &OperationIntent) -> Result<(), String> {
    let Some(source) = intent.source.as_ref().filter(|_| relocates(intent.kind)) else {
        return Ok(());
    };
    let anchored = source.filesystem == Filesystem::Local
        && (editor.world.cwd.starts_with(&source.path)
            || editor
                .world
                .state_dir
                .as_ref()
                .is_some_and(|state| state.starts_with(&source.path)));
    if anchored {
        return Err(format!(
            "{} contains an active workspace/cwd/state anchor; relocation is not authorized",
            source.label()
        ));
    }
    Ok(())
}

/// Whether the open documents allow `intent` to touch the paths they name.
fn open_documents_allow(
    editor: &Editor,
    intents: &[OperationIntent],
    intent: &OperationIntent,
    own_draft: Option<DocumentId>,
) -> Result<(), String> {
    for (document, entry) in editor.world.docs.iter() {
        let Some(location) = entry
            .file_target(&editor.world.cwd)
            .and_then(|target| target.resource_location())
        else {
            continue;
        };
        let affected = intent
            .source
            .iter()
            .chain(intent.destination.iter())
            .any(|resource| intersects(resource, &location));
        // Another folder's pending edits (or its apply in flight)
        // name these paths; a clean listing just lists again.
        if affected
            && own_draft != Some(document)
            && entry
                .directory_metadata_ref()
                .and_then(|source| source.draft.as_ref())
                .is_some_and(|draft| entry.buf().is_dirty() || !draft.editable())
        {
            return Err(format!(
                "{} has pending edits; write (:w) or drop (:e!) them first",
                location.label()
            ));
        }
        if affected && write_pending(editor, document) {
            return Err(format!(
                "save/edit admission/verification is pending for {}",
                location.label()
            ));
        }
        if intent.destination.as_ref() == Some(&location) && !vacates(intents, &location) {
            return Err(format!(
                "destination {} is already owned by an open document, including its unsaved text",
                location.label()
            ));
        }
    }
    Ok(())
}

fn write_pending(editor: &Editor, document: DocumentId) -> bool {
    editor.files.io.save_pending_for(document)
        || matches!(editor.lsp_state.after_format.as_ref(),
            Some(super::super::lsp::state::AfterFormat::Save { document: owner, .. }) if *owner == document)
        || editor.remote_write_blocks_refresh(document)
}

/// Some intent of the batch moves or removes what now sits at `location`.
fn vacates(intents: &[OperationIntent], location: &ResourceLocation) -> bool {
    intents
        .iter()
        .any(|other| other.source.as_ref() == Some(location) && relocates(other.kind))
}

/// What one committed step did to the namespace.
struct Committed<'a> {
    intent: &'a OperationIntent,
    source: Option<&'a ResourceLocation>,
    destination: Option<&'a ResourceLocation>,
    destination_after: Option<&'a Observation>,
    moving: bool,
    removing: bool,
}

/// An open document under a moved or removed path, with its new location
/// when it has one.
struct Affected {
    document: DocumentId,
    old: ResourceLocation,
    new: Option<ResourceLocation>,
}

impl<'a> Committed<'a> {
    fn new(operation: &'a PreparedOperation, destination_after: Option<&'a Observation>) -> Self {
        Self {
            intent: &operation.intent,
            source: operation.source.as_ref().map(|source| &source.location),
            destination: operation
                .destination
                .as_ref()
                .map(|destination| &destination.location),
            destination_after,
            moving: matches!(
                operation.intent.kind,
                OperationKind::Rename | OperationKind::Restore
            ),
            removing: matches!(
                operation.intent.kind,
                OperationKind::Trash | OperationKind::Remove
            ),
        }
    }

    fn moved_to(&self) -> Option<&'a ResourceLocation> {
        self.destination.filter(|_| self.moving)
    }

    fn logical_moved_to(&self) -> Option<&'a ResourceLocation> {
        self.intent.destination.as_ref().filter(|_| self.moving)
    }

    /// The intent spelled the source differently from the resolved operation.
    fn logical_alias(&self) -> bool {
        self.intent.source.as_ref() != self.source
    }

    /// Every spelling of the resource: the resolved operation locations AND
    /// the intent's logical spelling. A symlinked parent names the same
    /// resource incarnation; pathname matching on the resolved spelling alone
    /// would leave alias-keyed previews and directory views addressing content
    /// that no longer exists there.
    fn spellings(&self) -> Vec<&'a ResourceLocation> {
        self.source
            .into_iter()
            .chain(self.destination)
            .chain(self.intent.source.iter())
            .chain(self.intent.destination.iter())
            .collect()
    }

    fn affected(&self, editor: &Editor) -> Vec<Affected> {
        let mut affected = Vec::new();
        let Some(source) = self.source.filter(|_| self.moving || self.removing) else {
            return affected;
        };
        for (document, entry) in editor.world.docs.iter() {
            let Some(location) = entry
                .file_target(&editor.world.cwd)
                .and_then(|target| target.resource_location())
            else {
                continue;
            };
            let logical = self.intent.source.as_ref().filter(|logical| {
                logical.filesystem == location.filesystem
                    && location.path.starts_with(&logical.path)
            });
            let base = if location.filesystem == source.filesystem
                && location.path.starts_with(&source.path)
            {
                Some(source)
            } else {
                logical
            };
            let Some(base) = base else {
                continue;
            };
            let new = self
                .moved_to()
                .and_then(|target| location.relocated(base, target));
            affected.push(Affected {
                document,
                old: location,
                new,
            });
        }
        affected
    }

    /// Rebind one affected document to its new location, or detach it.
    fn rebind(&self, editor: &mut Editor, affected: &Affected) {
        let document = affected.document;
        release_document(editor, document);
        let Some(destination) = &affected.new else {
            detach_document(editor, document, &affected.old);
            return;
        };
        if editor.doc(document).directory_metadata_ref().is_some() {
            relist_moved_directory(editor, document, destination);
            return;
        }
        match &destination.filesystem {
            Filesystem::Local => {
                let stamp = self
                    .destination_after
                    .filter(|_| self.source == Some(&affected.old))
                    .and_then(|value| value.modified)
                    .and_then(system_time)
                    .map(|modified| strop_core::DiskStamp {
                        modified,
                        object: None,
                        content: None,
                    });
                if let Some(entry) = editor.world.docs.get_mut(document) {
                    entry
                        .meta()
                        .relocate_file_binding(destination.path.clone(), stamp);
                }
            }
            // A rename keeps the bytes and the modification time, so the
            // stamp a save checks still describes the file.
            Filesystem::Remote(endpoint) => {
                editor.drop_remote_write(document);
                let file = strop_core::workspace::RemoteFile::from_path(
                    endpoint.clone(),
                    destination.path.clone(),
                );
                match (file, editor.world.docs.get_mut(document)) {
                    (Ok(file), Some(entry)) => {
                        let name = file.to_string();
                        if let DocumentSource::Remote(source) = &mut entry.source {
                            source.file = file;
                            entry.meta().set_name(Some(name));
                        }
                    }
                    (Err(error), _) => {
                        editor.world.message = format!("relocation refused: {error}");
                    }
                    _ => {}
                }
            }
        }
    }

    /// Directory views follow the move, go stale, and remote ones reload.
    fn refresh_directories(&self, editor: &mut Editor, touched: &[&ResourceLocation]) {
        let directories: Vec<_> = editor
            .world
            .docs
            .iter()
            .filter_map(|(id, entry)| entry.directory_metadata_ref().map(|_| id))
            .collect();
        let mut remote_reloads = Vec::new();
        for id in directories {
            let Some(entry) = editor.world.docs.get_mut(id) else {
                continue;
            };
            let Some(directory) = entry.directory_metadata_mut() else {
                continue;
            };
            if self.moving || self.removing {
                if let Some(source) = self.source {
                    directory.record_relocation(source, self.moved_to());
                }
                if let Some(logical) = self.intent.source.as_ref().filter(|_| self.logical_alias())
                {
                    directory.record_relocation(logical, self.logical_moved_to());
                }
            }
            let listed = touched.iter().any(|location| {
                location.filesystem == directory.location.filesystem
                    && (location.path.parent() == Some(directory.location.path.as_path())
                        || directory.location.path.starts_with(&location.path))
            });
            if !listed {
                continue;
            }
            directory.stale = Some("filesystem changed; refresh required".into());
            // A host is not watched: its listing reloads now.
            if directory.location.filesystem.is_remote() {
                remote_reloads.push(id);
            }
        }
        for id in remote_reloads {
            let _ = editor.start_directory_task(
                id,
                crate::reducers::files::directory::DirectoryTask::Reload,
                None,
            );
        }
    }

    fn relocate_history(&self, editor: &mut Editor) {
        editor.relocate_directory_history(self.source, self.moved_to(), self.removing);
        if (self.moving || self.removing) && self.logical_alias() {
            editor.relocate_directory_history(
                self.intent.source.as_ref(),
                self.logical_moved_to(),
                self.removing,
            );
        }
    }
}

/// Drop everything derived from the document's old location.
fn release_document(editor: &mut Editor, document: DocumentId) {
    editor.cancel_directory_filter(document);
    editor.lsp_close_document(document);
    editor.revoke_git_requests_for(document);
    editor.git.blame_gutters.remove(&document);
    editor
        .analysis
        .forget(super::super::analysis::AnalysisTarget::Document(document));
}

/// A folder that moved lists again at its new path. Its rows named the old
/// one, so pending edits go with it.
fn relist_moved_directory(
    editor: &mut Editor,
    document: DocumentId,
    destination: &ResourceLocation,
) {
    let dropped = editor.world.docs.get_mut(document).is_some_and(|entry| {
        let dropped = entry.buf().is_dirty();
        if let Some(source) = entry.directory_metadata_mut() {
            source.location = destination.clone();
            source.draft = None;
        }
        entry.meta().set_name(Some(destination.label()));
        entry
            .meta()
            .set_readonly(strop_core::ReadonlyReason::DirectoryOperation);
        entry.meta().mark_clean();
        dropped
    });
    if dropped {
        editor.world.message = format!(
            "{} moved; its pending edits were dropped",
            destination.label()
        );
    }
    if let Err(error) = editor.start_directory_task(
        document,
        crate::reducers::files::directory::DirectoryTask::Reload,
        None,
    ) {
        editor.world.message = error;
    }
}

/// The original is gone: the text survives as a dirty scratch buffer.
fn detach_document(editor: &mut Editor, document: DocumentId, old: &ResourceLocation) {
    editor.drop_remote_write(document);
    if let Some(entry) = editor.world.docs.get_mut(document) {
        entry.meta().detach_file_binding();
        entry
            .meta()
            .set_name(Some(format!("detached {} — original removed", old.label())));
        entry.meta().clear_readonly();
        entry.meta().mark_dirty();
        entry.syntax_hint = Some(old.path.clone());
        entry.source = DocumentSource::Scratch;
    }
}

fn rerender_collections(editor: &mut Editor, documents: &[DocumentId]) {
    let collections: Vec<_> = editor
        .collect
        .collections
        .iter()
        .filter(|(_, collection)| {
            collection
                .excerpts
                .iter()
                .any(|excerpt| documents.contains(&excerpt.source))
        })
        .map(|(id, _)| *id)
        .collect();
    for collection in collections {
        editor.collection_render_view(collection);
    }
}

fn drop_previews(editor: &mut Editor, touched: &[&ResourceLocation]) {
    let previews: Vec<_> = editor
        .view
        .previews
        .keys()
        .filter(|path| {
            touched.iter().any(|location| {
                location.filesystem == path.filesystem
                    && (path.path.starts_with(&location.path)
                        || location.path.starts_with(&path.path))
            })
        })
        .cloned()
        .collect();
    for path in previews {
        editor.view.previews.remove(&path);
        if let Some(worker::Load::Running(ticket)) = editor.picker.preview_loads.remove(&path) {
            editor
                .scheduler
                .cancel(ticket.request, worker::CancelReason::Superseded);
        }
        editor
            .analysis
            .forget(super::super::analysis::AnalysisTarget::Preview(path));
    }
}

impl Editor {
    pub(super) fn filesystem_admission(
        &self,
        intents: &[OperationIntent],
        own_draft: Option<DocumentId>,
    ) -> Result<(), String> {
        let local_write_pending = self.local_write_pending();
        for intent in intents {
            for location in intent.source.iter().chain(intent.destination.iter()) {
                resource_available(self, location, local_write_pending)?;
            }
            anchors_stay(self, intent)?;
            open_documents_allow(self, intents, intent, own_draft)?;
        }
        Ok(())
    }

    pub(super) fn reconcile_filesystem_step(&mut self, receipt: &StepReceipt) {
        let StepOutcome::Committed {
            destination_after, ..
        } = &receipt.outcome
        else {
            return;
        };
        self.invalidate_filesystem_completions();
        let step = Committed::new(&receipt.operation, destination_after.as_ref());
        let affected = step.affected(self);
        for document in &affected {
            step.rebind(self, document);
        }
        self.lsp_retire_workspace_servers();
        let documents: Vec<_> = affected.iter().map(|affected| affected.document).collect();
        self.invalidate_filesystem_text_review(&documents);
        rerender_collections(self, &documents);
        let touched = step.spellings();
        drop_previews(self, &touched);
        step.refresh_directories(self, &touched);
        step.relocate_history(self);
        for glue in self
            .picker
            .active
            .iter_mut()
            .chain(self.picker.retained_search.iter_mut())
        {
            if let Some(context) = glue.search.as_mut() {
                context.refresh_requested = true;
            }
        }
        self.filesystem_picker_changed();
        if !self.world.docs.is_empty() && documents.contains(&self.current()) {
            self.discover_git();
            self.lsp_attach_document(self.current());
        }
    }
}
fn system_time(time: strop_core::workspace::FileTime) -> Option<std::time::SystemTime> {
    let base = if time.seconds >= 0 {
        std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(time.seconds as u64))?
    } else {
        std::time::UNIX_EPOCH
            .checked_sub(std::time::Duration::from_secs(time.seconds.unsigned_abs()))?
    };
    base.checked_add(std::time::Duration::from_nanos(u64::from(time.nanos)))
}
