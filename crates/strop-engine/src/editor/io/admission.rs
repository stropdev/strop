//! Open-request admission and freshness checks.
use super::open::OpenRead;
use super::{
    Editor, FileTarget, IoEvent, Navigation, OpenDestination, OpenIntent, OpenKey, Opened,
};
use crate::editor::picker::walk::Visit;
use std::path::PathBuf;
use std::sync::Arc;
use strop_core::id::DocumentId;
use strop_core::worker::{self, CancelToken, Completion, FailureKind, Outcome, Ticket};

/// Cases a request settles without reading: a path under mutation, a
/// directory view that refreshes by listing again, and a snapshot whose
/// save is still unsettled.
fn settled_without_open(editor: &mut Editor, target: &FileTarget, intent: &OpenIntent) -> bool {
    if target
        .resource_location()
        .is_some_and(|location| editor.files.filesystem.blocks(&location))
    {
        editor.world.message = "a change to this path is still being applied or checked".into();
        return true;
    }
    if !matches!(intent, OpenIntent::Refresh) {
        return false;
    }
    if editor.directory().is_some() {
        if let Err(error) = editor.start_directory_task(
            editor.current(),
            crate::reducers::files::directory::DirectoryTask::Reload,
            None,
        ) {
            editor.world.message = error;
        }
        return true;
    }
    if editor.remote_write_blocks_refresh(editor.current()) {
        editor.world.message =
            "save pending or unconfirmed; settle or verify before refreshing this snapshot".into();
        return true;
    }
    false
}

/// Whether an already open document answers the request without a read.
fn reusable(editor: &Editor, document: DocumentId, intent: &OpenIntent) -> bool {
    match intent {
        OpenIntent::Refresh => false,
        // These list a directory again unless the open view is one.
        OpenIntent::Browse | OpenIntent::DirectoryParent { .. } | OpenIntent::RemoteDestination => {
            editor.doc(document).directory_metadata_ref().is_none()
        }
        _ => true,
    }
}

/// The listings a new read may reuse: open directory views, then saved ones
/// for other locations.
fn previous_directories(editor: &Editor) -> Vec<crate::world::document::Directory> {
    let mut previous: Vec<_> = editor
        .world
        .docs
        .iter()
        .filter_map(|(_, doc)| doc.directory_metadata_ref().cloned())
        .collect();
    for saved in editor.files.directories.views.values() {
        if !previous
            .iter()
            .any(|source| source.location == saved.directory.location)
        {
            previous.push(saved.directory.clone());
        }
    }
    previous
}

/// The bytes a workspace symbol was found in, when its list still holds them.
/// The picker no longer owns this open. Compare the actual loaded rope on the
/// I/O worker; a same-stat rewrite is not a witness.
fn symbol_witness(editor: &Editor, intent: &OpenIntent) -> Option<Arc<strop_picker::DiskShard>> {
    let OpenIntent::Symbol {
        query: Some(query), ..
    } = intent
    else {
        return None;
    };
    editor
        .analysis
        .symbols
        .jump
        .as_ref()
        .filter(|jump| jump.query == *query)
        .and_then(|jump| jump.disk.clone())
}

fn rope_matches(disk: &strop_picker::DiskShard, opened: &Opened, cancel: &CancelToken) -> bool {
    let mut bytes = disk.source();
    let rope = opened.document.buf().text();
    bytes.len() == rope.len_bytes()
        && rope.chunks().all(|chunk| {
            if cancel.is_cancelled() || !bytes.starts_with(chunk.as_bytes()) {
                return false;
            }
            bytes = &bytes[chunk.len()..];
            true
        })
}

fn read_job(
    work: OpenRead,
    disk: Option<Arc<strop_picker::DiskShard>>,
    ticket: Ticket<OpenKey>,
    tx: super::IoTx,
) -> crate::effect::EngineJob {
    let recorded = ticket.key.clone();
    crate::effect::EngineJob::worker(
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
                if !rope_matches(&disk, opened, &cancel) {
                    return Outcome::failed(
                        FailureKind::InvalidInput,
                        "workspace symbol target changed — reopen the list",
                    );
                }
            }
            outcome
        },
    )
}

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
        if settled_without_open(self, &target, &intent) {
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
        if let Some(id) = existing.filter(|&id| reusable(self, id, &intent)) {
            let is_directory = self.doc(id).directory_metadata_ref().is_some();
            if (requires_file && is_directory) || (browse && !is_directory) {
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
        let work = OpenRead {
            local: self.files.filesystem.local().clone(),
            previous_directories: previous_directories(self),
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
        let disk = symbol_witness(self, &ticket.key.intent);
        let job = read_job(work, disk, ticket, tx);
        self.launch_engine_job(request, job);
    }

    pub(super) fn open_fresh(&self, key: &OpenKey, visit: Option<&Visit>) -> bool {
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
}
