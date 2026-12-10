use super::*;
impl Editor {
    pub(crate) fn start_directory_task(
        &mut self,
        document: DocumentId,
        task: DirectoryTask,
        query: Option<String>,
    ) -> Result<(), String> {
        let mut source = self
            .docs
            .get(document)
            .and_then(|document| document.directory_metadata_ref())
            .cloned()
            .ok_or("operation requires a Directory buffer")?;
        if let Some(query) = query {
            source.filter = query;
        }
        self.cancel_directory_filter(document);
        let request = self
            .scheduler
            .ids
            .allocate()
            .map_err(|error| error.message)?;
        let key = FilterKey {
            document,
            revision: self.doc(document).buf().revision(),
            location: source.location.clone(),
            query: source.filter.clone(),
            focus: self.focus_epoch,
            task,
            draft: source.draft.as_ref().map(|draft| draft.id),
        };
        let ticket = Ticket {
            request,
            key: key.clone(),
        };
        self.directories.filters.insert(request, key);
        match self.tape.request("directory.update", &ticket) {
            Ok(false) => return Ok(()),
            Ok(true) => {}
            Err(error) => {
                self.directory_filter_done(Completion {
                    ticket,
                    outcome: Outcome::failed(FailureKind::Protocol, error.to_string()),
                });
                return Ok(());
            }
        }
        let client = self.remote_client();
        let local = self.filesystem.local().clone();
        let tx = self.io.tx.clone();
        let handle = worker::spawn(
            "directory-update",
            move |outcome| {
                strop_core::shutdown::send_or_shutdown(
                    &tx,
                    IoEvent::DirectoryFilter(Box::new(Completion { ticket, outcome })),
                );
            },
            move |token| {
                let work = || -> Result<Opened, String> {
                    if task == DirectoryTask::Reload {
                        let listed = crate::editor::namespace::list(
                            &local,
                            &source.location,
                            &client,
                            &token,
                        )
                        .map_err(|error| error.to_string())?;
                        let filter = std::mem::take(&mut source.filter);
                        let show_hidden = source.show_hidden;
                        source = Directory::from_listing(listed.directory, listed.connection);
                        source.filter = filter;
                        source.show_hidden = show_hidden;
                    }
                    apply_filter(&mut source, &token)?;
                    let canonical = FileTarget::from_location(&source.location)
                        .map_err(|error| error.to_string())?;
                    Ok(Opened {
                        document: source.into_document(request)?,
                        canonical,
                    })
                };
                match work() {
                    Ok(opened) => Outcome::Success(opened),
                    Err(_) if token.is_cancelled() => Outcome::Cancelled(CancelReason::Superseded),
                    Err(error) => Outcome::failed(FailureKind::Io, error),
                }
            },
        );
        self.scheduler.handles.insert(request, handle);
        Ok(())
    }
}
