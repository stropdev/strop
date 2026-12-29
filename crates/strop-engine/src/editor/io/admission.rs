//! Open-request admission, freshness checks, and publication into the editor.
use super::{Editor, FileTarget, IoEvent, Navigation, OpenDestination, OpenIntent, OpenKey};
use crate::editor::picker::walk::Visit;
use std::path::PathBuf;
use strop_core::id::DocumentId;
use strop_core::worker::{self, Completion, FailureKind, Outcome, Ticket};

impl Editor {
    pub fn request_open(&mut self, path: PathBuf, intent: OpenIntent) {
        self.request_target(FileTarget::Local(path), intent);
    }

    pub(crate) fn request_target(&mut self, target: FileTarget, intent: OpenIntent) {
        self.request_target_in(target, intent, OpenDestination::Current);
    }

    pub(crate) fn request_target_in(
        &mut self,
        target: FileTarget,
        intent: OpenIntent,
        destination: OpenDestination,
    ) {
        self.request_with_visit(target, intent, destination, None);
    }

    pub(crate) fn existing_target(&self, path: &FileTarget) -> Option<DocumentId> {
        self.world
            .docs
            .iter()
            .find_map(|(id, document)| document.matches_target(path).then_some(id))
    }

    pub(crate) fn request_with_visit(
        &mut self,
        target: FileTarget,
        intent: OpenIntent,
        destination: OpenDestination,
        visit: Option<Visit>,
    ) {
        self.remember_directory_view();
        if target
            .resource_location()
            .is_some_and(|location| self.files.filesystem.blocks(&location))
        {
            self.world.message = "a change to this path is still being applied or checked".into();
            return;
        }
        if matches!(intent, OpenIntent::Refresh) && self.directory().is_some() {
            if let Err(error) = self.start_directory_task(
                self.current(),
                crate::reducers::files::directory::DirectoryTask::Reload,
                None,
            ) {
                self.world.message = error;
            }
            return;
        }
        if matches!(intent, OpenIntent::Refresh) && self.remote_write_blocks_refresh(self.current())
        {
            self.world.message =
                "save pending or unconfirmed; settle or verify before refreshing this snapshot"
                    .into();
            return;
        }
        let requires_file = intent.requires_file() || destination != OpenDestination::Current;
        let browse = matches!(
            intent,
            OpenIntent::Browse | OpenIntent::DirectoryParent { .. }
        ) || (matches!(intent, OpenIntent::Refresh) && self.directory().is_some());
        if !matches!(target, FileTarget::Remote(_))
            && matches!(intent, OpenIntent::RemoteDestination)
        {
            self.world.message = "a remote destination requires a remote target".into();
            return;
        }
        let path = match target {
            FileTarget::Local(path) => FileTarget::Local(self.world.cwd.join(path)),
            remote => remote,
        };
        self.cancel_open(worker::CancelReason::Superseded);
        let existing = self.existing_target(&path);
        if let Some(id) = existing.filter(|&id| {
            !matches!(intent, OpenIntent::Refresh)
                && (!matches!(
                    intent,
                    OpenIntent::Browse
                        | OpenIntent::DirectoryParent { .. }
                        | OpenIntent::RemoteDestination
                ) || self.doc(id).directory_metadata_ref().is_none())
        }) {
            if (requires_file && self.doc(id).directory_metadata_ref().is_some())
                || (browse && self.doc(id).directory_metadata_ref().is_none())
            {
                self.world.message = if browse {
                    "browse requires a directory"
                } else {
                    "this view requires a regular file"
                }
                .into();
                return;
            }
            if matches!(&intent, OpenIntent::Jump(jump) if !jump.fresh(self, &path)) {
                return;
            }
            self.finish_open(id, intent, destination, visit);
            return;
        }
        let request = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued.id,
            Err(error) => {
                self.world.message = error.message;
                return;
            }
        };
        let key = OpenKey {
            path: path.clone(),
            origin: self.current(),
            revision: self.buf().revision(),
            focus: self.world.focus_epoch,
            intent,
            destination,
        };
        let allow_new = destination == OpenDestination::Current
            && visit.is_none()
            && !matches!(key.intent, OpenIntent::SearchHit(_) | OpenIntent::Jump(_));
        if !matches!(key.intent, OpenIntent::CollectionSource { .. }) {
            self.files.io.navigation = Some(Navigation { request, visit });
        }
        self.files.io.open.insert(request, key.clone());
        self.world.message = format!("loading {path}");
        let tx = self.files.io.tx.clone();
        let ticket = Ticket { request, key };
        let work = super::open::OpenRead {
            local: self.files.filesystem.local().clone(),
            previous_directories: {
                let mut previous: Vec<_> = self
                    .world
                    .docs
                    .iter()
                    .filter_map(|(_, doc)| doc.directory_metadata_ref().cloned())
                    .collect();
                for saved in self.files.directories.views.values() {
                    if !previous
                        .iter()
                        .any(|source| source.location == saved.directory.location)
                    {
                        previous.push(saved.directory.clone());
                    }
                }
                previous
            },
            target: path,
            browse,
            requires_file,
            allow_new,
            client: self.remote_client(),
            reveal: match &ticket.key.intent {
                OpenIntent::DirectoryParent { child } => Some(child.clone()),
                _ => None,
            },
            request,
        };
        // The picker no longer owns this open. Compare the actual loaded
        // rope on the I/O worker; a same-stat rewrite is not a witness.
        let disk = match &ticket.key.intent {
            OpenIntent::Symbol {
                query: Some(query), ..
            } => self
                .analysis
                .symbols
                .jump
                .as_ref()
                .filter(|jump| jump.query == *query)
                .and_then(|jump| jump.disk.clone()),
            _ => None,
        };
        let recorded = ticket.key.clone();
        let job = crate::effect::EngineJob::worker(
            "io.open",
            &recorded,
            "strop-open",
            move |outcome| {
                strop_core::shutdown::ShutdownSender::deliver(
                    &tx,
                    IoEvent::Open(Box::new(Completion { ticket, outcome })),
                );
            },
            move |cancel| {
                let outcome = work.run(&cancel);
                if let (Some(disk), Outcome::Success(opened)) = (disk, &outcome) {
                    let mut bytes = disk.source();
                    let rope = opened.document.buf().text();
                    if bytes.len() != rope.len_bytes()
                        || !rope.chunks().all(|chunk| {
                            if cancel.is_cancelled() || !bytes.starts_with(chunk.as_bytes()) {
                                return false;
                            }
                            bytes = &bytes[chunk.len()..];
                            true
                        })
                    {
                        return Outcome::failed(
                            FailureKind::InvalidInput,
                            "workspace symbol target changed — reopen the list",
                        );
                    }
                }
                outcome
            },
        );
        self.launch_engine_job(request, job);
    }

    fn open_fresh(&self, key: &OpenKey, visit: Option<&Visit>) -> bool {
        if self.world.finishing {
            return false;
        }
        // Background work owns its operation generation, not the current focus.
        if let OpenIntent::CollectionSource { owner } = key.intent {
            return !self.world.docs.is_empty()
                && self
                    .collect
                    .build
                    .as_ref()
                    .is_some_and(|build| build.owner == owner);
        }
        if let OpenIntent::LspLocation { context, .. } = &key.intent {
            if visit.and_then(Visit::reference_step_root).is_none()
                && !self.lsp_context_fresh(context)
            {
                return false;
            }
        }
        // An edit of the origin means the user moved on. A readonly
        // origin cannot be edited: its revision moves only when the
        // editor refreshes it (a status buffer after the index changed),
        // which says nothing about where the user is.
        // A folder listed again under the request (after `:w` applied, or
        // an outside change) moved its rows, not the user: still fresh
        // while it holds no edits of theirs.
        !self.world.docs.is_empty()
            && self.current() == key.origin
            && self.world.focus_epoch == key.focus
            && if let OpenIntent::Jump(jump) = &key.intent {
                self.buf().revision() == key.revision && jump.fresh(self, &key.path)
            } else {
                self.buf().readonly
                    || self.buf().revision() == key.revision
                    || (self.directory().is_some() && !self.buf().is_dirty())
            }
    }

    /// Only after admission and coordinate checks. Copy before pushing so
    /// the source pane keeps its own unmodified jumplist.
    pub(crate) fn begin_jump_in(&mut self, destination: OpenDestination) {
        if destination != OpenDestination::Current {
            self.split_view(destination == OpenDestination::Right, self.current());
        }
        self.push_jump();
    }

    fn finish_open(
        &mut self,
        document: DocumentId,
        intent: OpenIntent,
        destination: OpenDestination,
        visit: Option<Visit>,
    ) {
        self.resolve_indent_for(document);
        if !matches!(intent, OpenIntent::Jump(_)) {
            self.rebind_file_jumps(document);
        }
        match intent {
            OpenIntent::Jump(jump) => jump.finish(self, document, destination),
            OpenIntent::SearchHit(hit) => {
                let Some(at) = visit
                    .as_ref()
                    .and_then(|visit| visit.position(self.doc(document).buf().text(), &hit))
                else {
                    self.world.message = format!(
                        "{}: search hit changed; refresh Search before opening it",
                        self.doc(document).label(&self.world.cwd)
                    );
                    return;
                };
                self.begin_jump_in(destination);
                self.jump_land(document, at);
                self.discover_git();
                self.lsp_attach_document(self.current());
            }
            OpenIntent::Symbol {
                query,
                buffer,
                name,
                location,
                line,
                column,
            } => {
                let stale = || "symbol target changed — reopen the list".to_owned();
                let mut disk_verified = false;
                if let Some(query) = query {
                    let jump = self
                        .analysis
                        .symbols
                        .jump
                        .take()
                        .filter(|jump| jump.query == query);
                    let evidence = self.world.tape.observe_owned(
                        "symbols.navigation_evidence",
                        &query,
                        || {
                            jump.map(|j| {
                                let root_live = self
                                    .world
                                    .workspaces
                                    .resolve(&j.root)
                                    .map(|(id, ctx)| (id, ctx.incarnation))
                                    == j.workspace;
                                let scan_live = if j.root.local_path().is_some() {
                                    j.epoch.is_some_and(|v| {
                                        v.load(std::sync::atomic::Ordering::Acquire)
                                    })
                                } else {
                                    j.workspace.is_some()
                                };
                                (root_live && scan_live, j.disk.is_some())
                            })
                        },
                    );
                    let Ok(Some((true, disk))) = evidence else {
                        self.world.message = stale();
                        return;
                    };
                    disk_verified = disk && buffer.is_none();
                }
                let doc = self.doc(document);
                if self.lsp_document_location(document).as_ref() != Some(&location)
                    || buffer.is_some_and(|b| b != (document, doc.buf().revision()))
                {
                    self.world.message = stale();
                    return;
                }
                let source = column;
                let (column, encoding) = match source {
                    strop_picker::SymbolColumn::Byte(column) => (
                        strop_lsp::ServerColumn::new(column.get()),
                        strop_lsp::PositionEncoding::Utf8,
                    ),
                    strop_picker::SymbolColumn::Server {
                        server,
                        encoding,
                        column,
                    } => {
                        if !self
                            .lsp_state
                            .servers
                            .iter()
                            .any(|s| s.ready && s.id == server)
                            || self
                                .lsp_state
                                .bindings
                                .get(&document)
                                .is_some_and(|b| b.server != server)
                            || (query.is_some()
                                && !self.lsp_state.attach.attached.iter().any(|a| {
                                    a.server == server
                                        && a.target == location.filesystem
                                        && location.path.starts_with(&a.root)
                                }))
                        {
                            self.world.message = stale();
                            return;
                        }
                        (column, encoding)
                    }
                };
                let text = doc.buf().text();
                let Ok(offset) = strop_lsp::checked_byte_offset(
                    text,
                    strop_lsp::ServerPosition { line, column },
                    encoding,
                ) else {
                    self.world.message = stale();
                    return;
                };
                // Unversioned workspace/symbol ranges do not certify the
                // server saw the target bytes. Check the actual name, or
                // corroborate a qualified label with this server's exact
                // documentSymbol selection. Never search for a nearby token.
                if query.is_some()
                    && !super::super::symbols::jump::token_at(text, offset.get(), &name)
                    && match source {
                        strop_picker::SymbolColumn::Byte(_) => !disk_verified,
                        strop_picker::SymbolColumn::Server { server, .. } => {
                            !super::super::symbols::jump::corroborates(
                                self,
                                document,
                                server,
                                strop_lsp::ServerPosition { line, column },
                                offset.get(),
                                &name,
                            )
                        }
                    }
                {
                    self.world.message = stale();
                    return;
                }
                self.begin_jump_in(destination);
                self.jump_land(document, offset.get());
                self.lsp_attach_document(document);
            }
            OpenIntent::LspLocation { context, position } => {
                let landed = match visit.as_ref().and_then(Visit::reference_step_root) {
                    Some(root) => {
                        self.land_server_location(document, position, context, destination, root)
                    }
                    None => self.finish_lsp_jump(document, position, context, destination),
                };
                if !landed {
                    return;
                }
            }
            OpenIntent::Split { vertical } => self.split_document(vertical, document),
            OpenIntent::Tab => super::super::tabs::open_document(self, document),
            // Background opens never move focus; a pending collection
            // build counts down and assembles when its sources land.
            OpenIntent::CollectionSource { owner } => self.collection_source_ready(owner),
            intent => {
                if destination != OpenDestination::Current
                    || matches!(intent, OpenIntent::Grep { .. })
                {
                    self.begin_jump_in(destination);
                }
                if matches!(intent, OpenIntent::AtLine { .. } | OpenIntent::Grep { .. }) {
                    self.switch_to_target(document);
                } else {
                    self.switch_to(document);
                }
                if self.doc(document).directory_metadata_ref().is_some()
                    && !self.doc(document).buf().is_dirty()
                {
                    self.restore_directory_view(document);
                }
                if matches!(
                    intent,
                    OpenIntent::Switch { readonly: true }
                        | OpenIntent::AtLine { readonly: true, .. }
                ) {
                    self.set_readonly(strop_core::ReadonlyReason::Command);
                }
                match intent {
                    OpenIntent::DirectoryParent { child } => {
                        if let Some(line) = self
                            .directory()
                            .and_then(|directory| directory.line_for(&child))
                        {
                            self.set_head(self.buf().line_start(line));
                            self.place_jump_target();
                        }
                    }
                    OpenIntent::AtLine { line, .. } => {
                        self.set_head(
                            self.buf()
                                .line_start(line.get().min(self.buf().last_content_line())),
                        );
                        self.run_motion("^");
                    }
                    OpenIntent::Grep { line, column } => {
                        let line = line.get().min(self.buf().last_content_line());
                        let offset = self
                            .buf()
                            .line_start(line)
                            .saturating_add(column.get())
                            .min(self.buf().line_end(line));
                        self.set_head(self.buf().clamp_boundary(offset));
                        // grep/symbol landings use the 0051 §7
                        // placement: center unless comfortably visible
                        self.place_jump_target();
                    }
                    _ => {}
                }
                self.remember_directory_view();
                self.remember_remote_destination();
                self.discover_git();
                self.lsp_attach_document(self.current());
                self.recovery_offer_for(document);
            }
        }
        if let Some(visit) = visit {
            visit.set_walk_list(self);
        }
    }

    pub(super) fn open_done(&mut self, completion: Completion<OpenKey, super::Opened>) {
        let request = completion.ticket.request;
        if !self.end_engine_ticket(request, &completion.outcome) {
            return;
        }
        if self.files.io.open.get(&request) != Some(&completion.ticket.key) {
            return;
        }
        let Some(key) = self.files.io.open.remove(&request) else {
            return;
        };
        let visit = self
            .files
            .io
            .navigation
            .take_if(|nav| nav.request == request)
            .and_then(|nav| nav.visit);
        if !self.open_fresh(&key, visit.as_ref()) {
            return;
        }
        match completion.outcome {
            Outcome::Success(mut opened) => {
                if matches!(key.intent, OpenIntent::Refresh) {
                    self.finish_refresh(key.origin, opened.document);
                    return;
                }
                if matches!(key.intent, OpenIntent::Jump(_))
                    && (opened.canonical != key.path || !opened.document.matches_target(&key.path))
                {
                    self.world.message = "jump target changed — reopen the list".into();
                    return;
                }
                if !self.cur().matches_target(&opened.canonical) {
                    opened.document.set_return_point(self.jump_record());
                }
                let existing = self.existing_target(&opened.canonical);
                // A canonical alias may have been edited since the read.
                // Check the rope that will actually receive the cursor before
                // inserting a document or dropping the pristine scratch.
                let target = existing.map_or(&opened.document, |id| self.doc(id));
                let admitted = match &visit {
                    Some(visit) => visit.admits(target, &key.intent),
                    None => !matches!(key.intent, OpenIntent::SearchHit(_)),
                };
                if !admitted {
                    if let Some(step) = visit.filter(Visit::can_skip) {
                        step.next(self);
                    } else if matches!(key.intent, OpenIntent::SearchHit(_)) {
                        self.world.message = format!(
                            "{}: search hit changed; refresh Search before opening it",
                            key.path
                        );
                    } else {
                        self.world.message = "location changed — reopen the list".into();
                    }
                    return;
                }
                if existing.is_some()
                    && matches!(key.intent, OpenIntent::Symbol { buffer: None, .. })
                {
                    self.world.message =
                        "symbol target opened while loading — reopen the list".into();
                    return;
                }
                let id = if let Some(id) = existing {
                    if self.doc(id).directory_metadata_ref().is_some() {
                        if let Err(error) = self.publish_source_snapshot(id, opened.document) {
                            self.world.message = error.to_string();
                            return;
                        }
                    }
                    id
                } else {
                    // Background loads never steal the view: the
                    // pristine scratch stays until a foreground
                    // open or the built collection replaces it.
                    let takes_focus = !matches!(key.intent, OpenIntent::CollectionSource { .. });
                    // A first remote open selects its exact directory (or
                    // file parent), never one mutable root per endpoint.
                    let root = opened
                        .document
                        .remote_metadata()
                        .map(|source| {
                            strop_core::workspace::ResourceLocation::remote(
                                source.file.endpoint().clone(),
                                source
                                    .file
                                    .path()
                                    .parent()
                                    .unwrap_or_else(|| std::path::Path::new("/"))
                                    .to_path_buf(),
                            )
                        })
                        .or_else(|| {
                            opened
                                .document
                                .directory_metadata_ref()
                                .map(|directory| directory.location.clone())
                        });
                    if let Some(root) =
                        root.filter(|root| self.world.workspaces.resolve(root).is_none())
                    {
                        if self.select_root(root).is_err() {
                            if let OpenIntent::CollectionSource { owner } = key.intent {
                                self.collection_source_ready(owner);
                            }
                            self.world.message =
                                format!("open {}: identity space exhausted", key.path);
                            return;
                        }
                    }
                    // Identity admission is the last fallible
                    // step (0056 AR13): no view/mru state moves early.
                    let mut document = opened.document;
                    if !takes_focus {
                        // On loan until the user takes it (0101 §6.1).
                        document.loan = Some(document.buf().revision());
                    }
                    let admitted = self.insert_document(document);
                    let Ok(id) = admitted else {
                        if let OpenIntent::CollectionSource { owner } = key.intent {
                            self.collection_source_ready(owner);
                        }
                        self.world.message = format!("open {}: identity space exhausted", key.path);
                        return;
                    };
                    if takes_focus
                        && key.destination == OpenDestination::Current
                        && !matches!(key.intent, OpenIntent::Jump(_))
                    {
                        self.drop_stale_scratch(id);
                    }
                    self.world.generation += 1;
                    self.world.mru.push(id);
                    id
                };
                self.world.message.clear();
                let user_open = matches!(
                    key.intent,
                    OpenIntent::Switch { .. } | OpenIntent::Split { .. } | OpenIntent::Tab
                );
                self.finish_open(id, key.intent, key.destination, visit);
                if self.current() == id
                    && matches!(&key.path, FileTarget::Local(_))
                    && user_open
                    && matches!(self.cur().source, super::super::DocumentSource::File)
                    && self.buf().disk_stamp().is_none()
                {
                    // Vim's `"name" [New]`: the path did not exist, so an
                    // empty buffer was opened and only `:w` creates it.
                    self.world.message =
                        format!("\"{}\" [new file]", self.cur().label(&self.world.cwd));
                }
            }
            Outcome::Failed { failure, .. } => {
                if matches!(failure.kind, FailureKind::Io | FailureKind::InvalidInput) {
                    if let Some(step) = visit.filter(Visit::can_skip) {
                        step.next(self);
                        return;
                    }
                }
                if let OpenIntent::CollectionSource { owner } = key.intent {
                    self.collection_source_ready(owner);
                }
                if let Some(source) = self
                    .world
                    .docs
                    .get_mut(key.origin)
                    .and_then(|doc| doc.directory_metadata_mut())
                {
                    source.stale = Some(failure.message.clone());
                }
                self.world.message = format!("open {}: {}", key.path, failure.message);
            }
            Outcome::Cancelled(_) => {}
        }
    }
}
