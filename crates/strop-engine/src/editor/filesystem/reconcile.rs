use super::super::DocumentSource;
use super::*;
use strop_core::workspace::Filesystem;
fn intersects(left: &ResourceLocation, right: &ResourceLocation) -> bool {
    left.filesystem == right.filesystem
        && (left.path.starts_with(&right.path) || right.path.starts_with(&left.path))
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
                if location.filesystem == Filesystem::Local && local_write_pending {
                    return Err("local save/save-as is still in progress; wait before preparing filesystem mutations".into());
                }
                if self.files.filesystem.blocks(location) {
                    return Err(format!(
                        "a change to {} is still being applied or checked",
                        location.label()
                    ));
                }
                for key in self.files.io.open.values() {
                    if key
                        .path
                        .resource_location()
                        .is_some_and(|opened| intersects(&opened, location))
                    {
                        return Err(format!(
                            "an open/refresh is still pending for {}",
                            location.label()
                        ));
                    }
                }
            }
            if let Some(source) = intent.source.as_ref().filter(|_| {
                matches!(
                    intent.kind,
                    OperationKind::Rename
                        | OperationKind::Trash
                        | OperationKind::Remove
                        | OperationKind::Restore
                )
            }) {
                if source.filesystem == Filesystem::Local
                    && (self.world.cwd.starts_with(&source.path)
                        || self
                            .world
                            .state_dir
                            .as_ref()
                            .is_some_and(|state| state.starts_with(&source.path)))
                {
                    return Err(format!(
                        "{} contains an active workspace/cwd/state anchor; relocation is not authorized",
                        source.label()
                    ));
                }
            }
            for (document, entry) in self.world.docs.iter() {
                let Some(location) = entry
                    .file_target(&self.world.cwd)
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
                if affected
                    && (self.files.io.save_pending_for(document)
                        || matches!(self.lsp_state.after_format.as_ref(),
                            Some(super::super::lsp::state::AfterFormat::Save { document: owner, .. }) if *owner == document)
                        || self.remote_write_blocks_refresh(document))
                {
                    return Err(format!(
                        "save/edit admission/verification is pending for {}",
                        location.label()
                    ));
                }
                if intent.destination.as_ref() == Some(&location) {
                    let vacated = intents.iter().any(|other| {
                        other.source.as_ref() == Some(&location)
                            && matches!(
                                other.kind,
                                OperationKind::Rename
                                    | OperationKind::Trash
                                    | OperationKind::Remove
                                    | OperationKind::Restore
                            )
                    });
                    if !vacated {
                        return Err(format!(
                            "destination {} is already owned by an open document, including its unsaved text",
                            location.label()
                        ));
                    }
                }
            }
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
        let operation = &receipt.operation;
        let source = operation.source.as_ref().map(|source| &source.location);
        let destination = operation
            .destination
            .as_ref()
            .map(|destination| &destination.location);
        let moving = matches!(
            operation.intent.kind,
            OperationKind::Rename | OperationKind::Restore
        );
        let removing = matches!(
            operation.intent.kind,
            OperationKind::Trash | OperationKind::Remove
        );
        let mut affected = Vec::new();
        if moving || removing {
            if let Some(source) = source {
                for (document, entry) in self.world.docs.iter() {
                    let Some(location) = entry
                        .file_target(&self.world.cwd)
                        .and_then(|target| target.resource_location())
                    else {
                        continue;
                    };
                    let logical = operation.intent.source.as_ref().filter(|logical| {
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
                    if let Some(base) = base {
                        let target = if moving {
                            destination.and_then(|target| location.relocated(base, target))
                        } else {
                            None
                        };
                        affected.push((document, location, target));
                    }
                }
            }
        }
        for (document, old, destination) in &affected {
            self.cancel_directory_filter(*document);
            self.lsp_close_document(*document);
            self.revoke_git_requests_for(*document);
            self.git.blame_gutters.remove(document);
            self.analysis
                .forget(super::super::analysis::AnalysisTarget::Document(*document));
            if let Some(destination) = destination {
                let directory = self.doc(*document).directory_metadata_ref().is_some();
                if directory {
                    // A folder that moved lists again at its new path. Its
                    // rows named the old one, so pending edits go with it.
                    let dropped = self.world.docs.get_mut(*document).is_some_and(|entry| {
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
                        self.world.message = format!(
                            "{} moved; its pending edits were dropped",
                            destination.label()
                        );
                    }
                    if let Err(error) = self.start_directory_task(
                        *document,
                        crate::reducers::files::directory::DirectoryTask::Reload,
                        None,
                    ) {
                        self.world.message = error;
                    }
                } else if destination.filesystem == Filesystem::Local {
                    let stamp = if source == Some(old) {
                        destination_after
                            .as_ref()
                            .and_then(|value| value.modified)
                            .and_then(system_time)
                            .map(|modified| strop_core::DiskStamp {
                                modified,
                                object: None,
                                content: None,
                            })
                    } else {
                        None
                    };
                    if let Some(entry) = self.world.docs.get_mut(*document) {
                        entry
                            .meta()
                            .relocate_file_binding(destination.path.clone(), stamp);
                    }
                } else if let Filesystem::Remote(endpoint) = &destination.filesystem {
                    // A rename keeps the bytes and the modification time,
                    // so the stamp a save checks still describes the file.
                    self.drop_remote_write(*document);
                    let file = strop_core::workspace::RemoteFile::from_path(
                        endpoint.clone(),
                        destination.path.clone(),
                    );
                    match (file, self.world.docs.get_mut(*document)) {
                        (Ok(file), Some(entry)) => {
                            let name = file.to_string();
                            if let DocumentSource::Remote(source) = &mut entry.source {
                                source.file = file;
                                entry.meta().set_name(Some(name));
                            }
                        }
                        (Err(error), _) => {
                            self.world.message = format!("relocation refused: {error}");
                        }
                        _ => {}
                    }
                }
            } else {
                self.drop_remote_write(*document);
                if let Some(entry) = self.world.docs.get_mut(*document) {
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
        }
        self.lsp_retire_workspace_servers();
        let documents: Vec<_> = affected.iter().map(|(document, _, _)| *document).collect();
        self.invalidate_filesystem_text_review(&documents);
        let collections: Vec<_> = self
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
            self.collection_render_view(collection);
        }
        // Retire by every spelling of the resource: the resolved operation
        // locations AND the intent's logical spelling. A symlinked parent
        // names the same resource incarnation; pathname matching on the
        // resolved spelling alone would leave alias-keyed previews and
        // directory views addressing content that no longer exists there.
        let touched: Vec<&ResourceLocation> = source
            .into_iter()
            .chain(destination)
            .chain(operation.intent.source.iter())
            .chain(operation.intent.destination.iter())
            .collect();
        let previews: Vec<_> = self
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
            self.view.previews.remove(&path);
            if let Some(worker::Load::Running(ticket)) = self.picker.preview_loads.remove(&path) {
                self.scheduler
                    .cancel(ticket.request, worker::CancelReason::Superseded);
            }
            self.analysis
                .forget(super::super::analysis::AnalysisTarget::Preview(path));
        }
        let directories: Vec<_> = self
            .world
            .docs
            .iter()
            .filter_map(|(id, entry)| entry.directory_metadata_ref().map(|_| id))
            .collect();
        let mut remote_reloads = Vec::new();
        for id in directories {
            let Some(entry) = self.world.docs.get_mut(id) else {
                continue;
            };
            if let Some(directory) = entry.directory_metadata_mut() {
                if moving || removing {
                    if let Some(source) = source {
                        directory
                            .record_relocation(source, if moving { destination } else { None });
                    }
                    if operation.intent.source.as_ref() != source {
                        if let Some(logical) = &operation.intent.source {
                            directory.record_relocation(
                                logical,
                                if moving {
                                    operation.intent.destination.as_ref()
                                } else {
                                    None
                                },
                            );
                        }
                    }
                }
                if touched.iter().any(|location| {
                    location.filesystem == directory.location.filesystem
                        && (location.path.parent() == Some(directory.location.path.as_path())
                            || directory.location.path.starts_with(&location.path))
                }) {
                    directory.stale = Some("filesystem changed; refresh required".into());
                    // A host is not watched: its listing reloads now.
                    if directory.location.filesystem.is_remote() {
                        remote_reloads.push(id);
                    }
                }
            }
        }
        for id in remote_reloads {
            let _ = self.start_directory_task(
                id,
                crate::reducers::files::directory::DirectoryTask::Reload,
                None,
            );
        }
        self.relocate_directory_history(source, if moving { destination } else { None }, removing);
        if (moving || removing) && operation.intent.source.as_ref() != source {
            self.relocate_directory_history(
                operation.intent.source.as_ref(),
                if moving {
                    operation.intent.destination.as_ref()
                } else {
                    None
                },
                removing,
            );
        }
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
