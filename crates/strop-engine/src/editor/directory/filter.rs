use super::*;
use strop_picker::query::{ContentPlan, FileSelectionPlan, SearchQuery};

/// Worker-only semantic compilation/projection; opening and filtering use one policy.
pub(crate) fn apply_filter(
    directory: &mut Directory,
    token: &strop_core::worker::CancelToken,
) -> Result<(), String> {
    let query = SearchQuery::parse(
        &directory.filter,
        &strop_picker::query::schema::FOLDER,
        Default::default(),
    );
    let selection = FileSelectionPlan::compile(&query).map_err(|error| error.message)?;
    if selection.ignored == Some(false) {
        return Err("Directory snapshots include ignored entries and do not evaluate ignore rules; use Search or an explicit path/glob filter".into());
    }
    let content = ContentPlan::compile(&query).map_err(|error| error.message)?;
    let mut visible = Vec::new();
    for (index, entry) in directory.entries.iter().enumerate() {
        if token.is_cancelled() {
            return Err("directory filter cancelled".into());
        }
        if (!directory.show_hidden || selection.hidden == Some(false))
            && entry
                .name
                .as_path()
                .as_os_str()
                .as_encoded_bytes()
                .starts_with(b".")
        {
            continue;
        }
        let name = entry
            .name
            .as_path()
            .to_str()
            .map(std::borrow::Cow::Borrowed)
            .unwrap_or_else(|| std::borrow::Cow::Owned(entry.name.display()));
        if selection.allows(&name) && content.as_ref().is_none_or(|plan| plan.matches_line(&name)) {
            visible.push(index);
        }
    }
    directory.visible = visible.into();
    directory.measure();
    Ok(())
}

impl Editor {
    pub(crate) fn filter_directory(&mut self, query: String) -> Result<(), String> {
        let source = self
            .directory()
            .ok_or(":filter narrows a folder; open one with :e dir or Space e")?;
        if self.buf().is_dirty() {
            return Err("write (:w) or drop (:e!) the pending changes first".into());
        }
        if source.filter == query {
            return Ok(());
        }
        self.start_directory_task(self.current(), DirectoryTask::Filter, Some(query))
    }
    pub(crate) fn cancel_directory_filter(&mut self, document: DocumentId) {
        let requests: Vec<_> = self
            .files
            .directories
            .filters
            .iter()
            .filter_map(|(&request, key)| (key.document == document).then_some(request))
            .collect();
        for request in requests {
            self.files.directories.filters.remove(&request);
            if let Some(handle) = self.scheduler.handles.remove(&request) {
                handle.cancel(CancelReason::Superseded);
            }
        }
    }
    pub(crate) fn directory_filter_done(&mut self, completion: Completion<FilterKey, Opened>) {
        let request = completion.ticket.request;
        if !self.end_engine_ticket(request, &completion.outcome) {
            return;
        }
        if self.files.directories.filters.get(&request) != Some(&completion.ticket.key) {
            return;
        }
        self.files.directories.filters.remove(&request);
        let key = completion.ticket.key;
        if self.world.finishing
            || self.world.docs.get(key.document).is_none_or(|doc| {
                let source = doc.directory_metadata_ref();
                let draft_reload = key.task == DirectoryTask::Reload
                    && key.draft.is_some()
                    && source
                        .and_then(|source| source.draft.as_ref())
                        .is_some_and(|draft| Some(draft.id) == key.draft);
                (!draft_reload && doc.buf().revision() != key.revision)
                    || source.is_none_or(|source| source.location != key.location)
            })
        {
            return;
        }
        let focused = self.current() == key.document && self.world.focus_epoch == key.focus;
        match completion.outcome {
            Outcome::Success(opened) => {
                let retained = self.doc(key.document).buf().is_dirty()
                    && self
                        .doc(key.document)
                        .directory_metadata_ref()
                        .and_then(|source| source.draft.as_ref())
                        .is_some_and(|draft| {
                            !matches!(
                                draft.phase,
                                super::super::filesystem::draft::Phase::Reloading
                            )
                        });
                if key.task == DirectoryTask::Reload && !retained {
                    if let Some(doc) = self.world.docs.get_mut(key.document) {
                        doc.meta().mark_clean();
                    }
                }
                match self.publish_source_snapshot(key.document, opened.document) {
                    Err(error) if focused => self.world.message = error.to_string(),
                    Ok(()) if retained && focused => {
                        self.world.message = "reloaded; your pending changes are kept".into();
                    }
                    _ => {}
                }
            }
            Outcome::Failed { failure, .. } => {
                if let Some(source) = self
                    .world
                    .docs
                    .get_mut(key.document)
                    .and_then(|doc| doc.directory_metadata_mut())
                {
                    source.stale = Some(failure.message.clone());
                }
                if focused {
                    self.world.message = failure.message;
                }
            }
            Outcome::Cancelled(_) => {}
        }
    }
}
