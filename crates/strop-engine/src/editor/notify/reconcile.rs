//! Applying drained records to documents: hint application, reload
//! admission/guarding, and guarded reload completion.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use strop_core::fs::notify::NotifyHint;
use strop_core::id::DocumentId;
use strop_core::worker::{self, Completion, Outcome};
use strop_core::workspace::Filesystem;

use super::super::document::ExternalChange;
use super::super::feedback::Notice;
use super::super::io::{IoEvent, Opened};
use super::super::DocumentSource;
use super::super::Editor;
use super::subscribe::reload_run;
use super::{Record, ReloadKey, SubscribedScope};
use crate::reducers::files::directory::DirectoryTask;
use crate::world::World;

impl Editor {
    /// A wake that finds the queue empty changes nothing. The producer pushes a record and then
    /// wakes, so a drain that ran in between leaves the later wake with nothing to observe;
    /// recording it would only put an empty `notify.drain` on the tape. Dropping it before the
    /// tape is replay-safe: the tape then holds neither the wake nor its drain, and replay never
    /// reads the live queue to decide (it has no watcher).
    pub fn notify_wake_is_noop(&self) -> bool {
        !self.world.tape.is_replay() && self.files.notify.queue.is_idle()
    }

    /// Apply registration before hints from the same drain. A hint
    /// stamped by a superseded identity never acts.
    pub(crate) fn handle_notify(&mut self) {
        // The wake is not the observation: the bounded queue may hold a
        // settled refusal or coalesced overflow. Replay has no watcher
        // thread to refill it, so consume the same typed drain in both
        // modes rather than guessing from Completion::Notify.
        let (records, queue_rescan) =
            match self
                .world
                .tape
                .observe_owned("notify.drain", &(), || self.files.notify.queue.drain())
            {
                Ok(drained) => drained,
                Err(error) => {
                    self.world.message = error.to_string();
                    return;
                }
            };
        if records.is_empty() && !queue_rescan {
            return;
        }
        let mut deferred: Vec<Record> = Vec::new();
        let mut rescan = queue_rescan;
        let mut hints: Vec<NotifyHint> = Vec::new();
        // Lifecycle applies first: the settle may race hints, and the
        // last settle wins.
        let (settles, rest): (Vec<_>, Vec<_>) = records
            .into_iter()
            .partition(|record| matches!(record, Record::Settled(_)));
        for record in settles {
            if let Record::Settled(outcome) = record {
                self.notify_settled(outcome);
            }
        }
        // Pass 2: identity-checked application: events stamped by a
        // superseded identity never act.
        for record in rest {
            let record_subscription = match &record {
                Record::Hints { subscription, .. } | Record::Overflow { subscription } => {
                    *subscription
                }
                Record::Boundary { subscription, .. } => *subscription,
                Record::Settled(_) => continue,
            };
            if Some(record_subscription) == self.files.notify.subscription {
                match record {
                    Record::Hints { hints: batch, .. } => hints.extend(batch),
                    Record::Overflow { .. } => rescan = true,
                    // The reconcile boundary's ordering guarantee lives in
                    // the consumers' snapshot semantics (picker cache) and
                    // the reload observation guards; the mark itself needs
                    // no editor-side state.
                    Record::Boundary { .. } | Record::Settled(_) => {}
                }
                continue;
            }
            if self.files.notify.subscribing() {
                // The local subscribe settle has not landed yet; defer so
                // the raced hints apply in order once identity exists.
                deferred.push(record);
            }
            // Otherwise: a dead generation's late events never act.
        }
        if !deferred.is_empty() {
            self.files.notify.queue.requeue_front(deferred);
        }
        if hints.iter().any(|hint| hint.path.is_empty()) {
            // A replacement at the same root name is a new incarnation,
            // even if this batch also contains an overflow.
            self.retire_warm_discovery();
            let port = self.scheduler.port();
            port.retire_root(&self.world.cwd);
            port.watching(&self.world.cwd, self.files.notify.push_coverage());
            rescan = true;
        }
        if rescan {
            self.notify_rescan();
            return;
        }
        if !hints.is_empty() {
            self.apply_notify_hints(hints);
        }
    }

    /// Only the first outcome ends the ticket. A later failure is the
    /// loss of a running service: drop coverage and rescan.
    fn notify_settled(&mut self, outcome: Outcome<SubscribedScope>) {
        if let Some(id) = self.files.notify.starting.take() {
            // settle drops a job's handle. On readiness the service still
            // needs it; dropping it now would stop the poll loop.
            let actor = self.scheduler.handles.remove(&id);
            if self.scheduler.settle(id, &outcome, |_| true) != Some(crate::effect::End::Finished) {
                return;
            }
            if matches!(outcome, Outcome::Success(_)) {
                self.files.notify.actor = actor;
            }
        } else if !self.files.notify.push_coverage() || !matches!(outcome, Outcome::Failed { .. }) {
            return; // Only loss of a live watch can follow a settlement.
        }
        match outcome {
            Outcome::Success(settled) => {
                self.files.notify.subscription = Some(settled.subscription);
                self.files.notify.root = Some(settled.root);
                self.files
                    .notify
                    .queue
                    .set_owned_trace(settled.owned_trace.map(|path| (settled.subscription, path)));
            }
            Outcome::Failed { failure, .. } => {
                self.files.notify.actor = None;
                let watched = self.files.notify.subscription.take().is_some();
                self.files.notify.root = None;
                self.files.notify.queue.set_owned_trace(None);
                self.world.message = format!(
                    "filesystem notifications unavailable: {}; freshness is on demand",
                    failure.message
                );
                if watched {
                    self.notify_rescan();
                }
            }
            Outcome::Cancelled(_) => {}
        }
        self.scheduler
            .port()
            .watching(&self.world.cwd, self.files.notify.push_coverage());
    }

    /// Hints against open state: every named document is observed by the
    /// guarded job. A clean one reloads; a dirty one gains external-change
    /// state only if the observation differs from its baseline (never
    /// clobbered, and the echo of its own `:w` is no change, #571); Directory buffers reobserve, Git signs refresh
    /// lazily and the search baseline invalidates the hinted subtrees.
    ///
    /// No filesystem call runs here (plan 0108 H7): a drain can carry
    /// tens of thousands of hints. Each hint names a path under the
    /// watched root; the root's resolved form, taken once by the watcher
    /// thread, gives its canonical twin, and both are looked up in one
    /// index of the open documents.
    fn apply_notify_hints(&mut self, hints: Vec<NotifyHint>) {
        let Sorted {
            reload,
            dirty,
            listings,
            picker_paths,
            git_touched,
        } = sort_hints(&self.world, self.files.notify.root.as_deref(), hints);
        // A dirty buffer is observed like a clean one: the hint may be the
        // echo of this editor's own `:w` (#571), which only the fresh
        // observation can tell from an outside change.
        for id in dirty {
            self.request_notify_reload(id);
        }
        for id in reload {
            self.request_notify_reload(id);
        }
        for id in listings {
            let _ = self.start_directory_task(id, DirectoryTask::Reload, None);
        }
        // A file hint (including our own :w) cannot by itself change the
        // HEAD/index ↔ live buffer diff. A real reload re-keys by revision.
        if git_touched {
            self.cancel_hunk_owner();
        }
        // any change under the root may be a change to the tree's status
        self.refresh_status_buffers();
        self.scheduler
            .port()
            .invalidate(&self.world.cwd, &picker_paths, false);
    }

    /// The editor's own git verbs rewrote these files (a discard): each
    /// open buffer on one gets what a watcher hint would give it — a
    /// guarded reload when clean, external-change state when dirty. A
    /// directory covers everything under it.
    pub(crate) fn files_rewritten(&mut self, paths: &[PathBuf]) {
        let open: Vec<(DocumentId, bool)> = self
            .world
            .docs
            .iter()
            .filter(|(_, document)| {
                matches!(document.source, DocumentSource::File)
                    && document.buf().path.as_ref().is_some_and(|path| {
                        paths.iter().any(|rewritten| path.starts_with(rewritten))
                    })
            })
            .map(|(id, document)| (id, document.buf().is_dirty()))
            .collect();
        for (id, dirty) in open {
            if dirty {
                self.notify_mark_external(id, ExternalChange::Changed);
            } else {
                self.request_notify_reload(id);
            }
        }
    }

    /// A conservative rescan obligation (overflow, queue bound, root
    /// replacement, lease loss): invalidate the whole affected baseline
    /// and reobserve before freshness is claimed again.
    pub(crate) fn notify_rescan(&mut self) {
        self.scheduler.port().invalidate(&self.world.cwd, &[], true);
        self.cancel_hunk_owner();
        self.refresh_status_buffers();
        let documents: Vec<DocumentId> = self.world.docs.iter().map(|(id, _)| id).collect();
        for id in documents {
            let source_matches = {
                let document = self.doc(id);
                match &document.source {
                    DocumentSource::File => document
                        .buf()
                        .path
                        .as_ref()
                        .is_some_and(|path| path.starts_with(&self.world.cwd)),
                    DocumentSource::Directory(directory) => {
                        matches!(directory.location.filesystem, Filesystem::Local)
                            && directory.location.path.starts_with(&self.world.cwd)
                    }
                    _ => false,
                }
            };
            if !source_matches {
                continue;
            }
            if matches!(self.doc(id).source, DocumentSource::Directory(_)) {
                let _ = self.start_directory_task(id, DirectoryTask::Reload, None);
            } else {
                // A dirty buffer is observed too: the hint may be the
                // echo of this editor's own `:w` (#571), which only the
                // fresh observation can tell from an outside change.
                self.request_notify_reload(id);
            }
        }
    }

    /// A dirty (or vanished-from-under-clean) document gains
    /// external-change state; the buffer and its edits are preserved.
    pub(super) fn notify_mark_external(&mut self, document: DocumentId, change: ExternalChange) {
        let Some(doc) = self.world.docs.get_mut(document) else {
            return;
        };
        if doc.external_change == Some(change) {
            return;
        }
        doc.external_change = Some(change);
        if !self.world.docs.is_empty() && self.current() == document {
            let label = self.doc(document).label(&self.world.cwd).into_owned();
            self.say(Notice::disk_change(&label, change, true));
        }
    }

    /// An observation can beat the receipt for the rename it observed. Once
    /// that store has settled, read afresh against the resulting baseline.
    pub(in crate::editor) fn notify_save_settled(&mut self, document: DocumentId) {
        if !self.files.notify.reloading.contains_key(&document)
            && self.files.notify.reload_again.remove(&document)
        {
            self.request_notify_reload(document);
        }
    }

    /// Spawn the guarded reload job for one local document.
    /// Re-hints during flight record one owed re-observation.
    fn request_notify_reload(&mut self, document: DocumentId) {
        if self.world.finishing {
            return;
        }
        if self.files.notify.reloading.contains_key(&document) {
            self.files.notify.reload_again.insert(document);
            return;
        }
        let Some(document_ref) = self.world.docs.get(document) else {
            return;
        };
        if !matches!(document_ref.source, DocumentSource::File) {
            return;
        }
        let Some(path) = document_ref.buf().path.clone().or_else(|| {
            document_ref
                .buf()
                .file_identity()
                .map(std::path::Path::to_path_buf)
        }) else {
            return;
        };
        let key = ReloadKey {
            document,
            revision: document_ref.buf().revision(),
            baseline: document_ref.buf().disk_stamp(),
            path,
        };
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
        let ticket = worker::Ticket {
            request,
            key: key.clone(),
        };
        let path = key.path.clone();
        self.files.notify.reloads.insert(request, key);
        self.files.notify.reloading.insert(document, request);
        let local = self.files.filesystem.local().clone();
        let tx = self.files.io.tx.clone();
        let recorded = ticket.key.clone();
        let job = crate::effect::EngineJob::worker(
            "notify.reload",
            &recorded,
            "fs-notify-reload",
            move |outcome| {
                strop_core::shutdown::send_or_shutdown(
                    &tx,
                    IoEvent::NotifyReload(Box::new(Completion { ticket, outcome })),
                );
            },
            move |cancel| reload_run(&local, &path, &cancel),
        );
        self.launch_engine_job(request, job);
    }

    /// Guarded publication (PUBLICATION): only a reload whose document,
    /// binding and revision still match, whose buffer is still clean,
    /// and whose fresh observation differs from the buffer's baseline
    /// may publish. A vanished file marks external change; a stale
    /// in-flight reload never clears newer edits.
    pub(crate) fn notify_reload_done(&mut self, completion: Completion<ReloadKey, Option<Opened>>) {
        let request = completion.ticket.request;
        if !self.end_engine_ticket(request, &completion.outcome) {
            return;
        }
        if self.files.notify.reloads.get(&request) != Some(&completion.ticket.key) {
            return;
        }
        self.files.notify.reloads.remove(&request);
        let key = completion.ticket.key;
        self.files.notify.reloading.remove(&key.document);
        if self.files.io.save_pending_for(key.document) {
            // The file may already be ours, but the buffer still has the old
            // stamp. Publishing now would advance its revision under :wq.
            self.files.notify.reload_again.insert(key.document);
            return;
        }
        let reobserve = self.files.notify.reload_again.remove(&key.document);
        let Some(document) = self.world.docs.get(key.document) else {
            return;
        };
        let still_bound = matches!(document.source, DocumentSource::File)
            && (document.buf().path.as_ref() == Some(&key.path)
                || document.buf().file_identity() == Some(key.path.as_path()));
        if !still_bound {
            return; // the binding moved on (save-as, operation receipt)
        }
        if document.buf().revision() != key.revision || document.buf().is_dirty() {
            // Edits landed (or were already there): the snapshot never
            // publishes. A dirty buffer takes external-change state
            // unless the observation is the baseline itself, which is the
            // echo of this editor's own write (#571).
            if document.buf().is_dirty() {
                if let Some(change) =
                    dirty_external_change(&completion.outcome, document.buf().disk_stamp())
                {
                    self.notify_mark_external(key.document, change);
                }
            }
            return;
        }
        if document.buf().disk_stamp() != key.baseline {
            // A save landed while the file was read (it bumps no revision):
            // the observation may be the file from before it. Look again.
            self.request_notify_reload(key.document);
            return;
        }
        match completion.outcome {
            Outcome::Success(Some(opened)) => {
                let observed_stamp = opened.document.buf().disk_stamp();
                if observed_stamp == document.buf().disk_stamp() {
                    // The baseline already covers this observation — an
                    // own-save receipt or a duplicate hint. Nothing to do.
                } else {
                    let label = self.doc(key.document).label(&self.world.cwd).into_owned();
                    let readonly = self.doc(key.document).buf().readonly;
                    let mut replacement = opened.document;
                    replacement.meta().set_readonly_flag(readonly);
                    match self.publish_source_snapshot(key.document, replacement) {
                        Ok(()) => {
                            self.world.message = format!("{label}: reloaded — changed on disk");
                        }
                        Err(error) => {
                            self.world.message = format!("{label}: reload failed: {error}");
                        }
                    }
                }
            }
            Outcome::Success(None) => {
                // Vanished or no longer a regular file: preserve the
                // buffer, surface the state, never clobber.
                self.notify_mark_external(key.document, ExternalChange::Deleted);
            }
            Outcome::Failed { .. } | Outcome::Cancelled(_) => {}
        }
        if reobserve
            && self
                .world
                .docs
                .get(key.document)
                .is_some_and(|document| !document.buf().is_dirty())
        {
            self.request_notify_reload(key.document);
        }
    }
}

fn dirty_external_change(
    outcome: &Outcome<Option<Opened>>,
    baseline: Option<strop_core::DiskStamp>,
) -> Option<ExternalChange> {
    match outcome {
        Outcome::Success(Some(opened)) if opened.document.buf().disk_stamp() == baseline => None,
        Outcome::Success(None) => Some(ExternalChange::Deleted),
        Outcome::Success(Some(_)) | Outcome::Failed { .. } => Some(ExternalChange::Changed),
        Outcome::Cancelled(_) => None,
    }
}

/// Every name an open local document or directory answers to.
struct OpenNames<'a> {
    files: HashMap<&'a Path, Vec<DocumentId>>,
    directories: HashMap<&'a Path, DocumentId>,
}

fn open_names(world: &World) -> OpenNames<'_> {
    let mut files: HashMap<&Path, Vec<DocumentId>> = HashMap::new();
    let mut directories: HashMap<&Path, DocumentId> = HashMap::new();
    for (id, document) in world.docs.iter() {
        match &document.source {
            DocumentSource::File => {
                for name in [
                    document.buf().path.as_deref(),
                    document.buf().file_identity(),
                ]
                .into_iter()
                .flatten()
                {
                    let bound = files.entry(name).or_default();
                    if !bound.contains(&id) {
                        bound.push(id);
                    }
                }
            }
            DocumentSource::Directory(directory)
                if matches!(directory.location.filesystem, Filesystem::Local) =>
            {
                directories.insert(directory.location.path.as_path(), id);
            }
            _ => {}
        }
    }
    OpenNames { files, directories }
}

/// What one drain's hints touch, each document once, in hint order.
#[derive(Default)]
struct Sorted {
    reload: Vec<DocumentId>,
    dirty: Vec<DocumentId>,
    listings: Vec<DocumentId>,
    picker_paths: Vec<PathBuf>,
    git_touched: bool,
}

fn push_once(ids: &mut Vec<DocumentId>, id: DocumentId) {
    if !ids.contains(&id) {
        ids.push(id);
    }
}

fn sort_hints(world: &World, root: Option<&Path>, hints: Vec<NotifyHint>) -> Sorted {
    use std::os::unix::ffi::OsStrExt;
    let names = open_names(world);
    let mut sorted = Sorted::default();
    for hint in hints {
        let relative = PathBuf::from(std::ffi::OsStr::from_bytes(&hint.path));
        let absolute = world.cwd.join(&relative);
        if relative
            .components()
            .any(|component| component.as_os_str() == ".git")
        {
            sorted.git_touched = true;
        }
        let canonical = root.map(|root| root.join(&relative));
        let bound = [Some(absolute.as_path()), canonical.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(|name| names.files.get(name))
            .flatten();
        for &id in bound {
            let dirty = world
                .docs
                .get(id)
                .is_some_and(|document| document.buf().is_dirty());
            if dirty {
                push_once(&mut sorted.dirty, id);
            } else {
                push_once(&mut sorted.reload, id);
            }
        }
        for name in [Some(absolute.as_path()), absolute.parent()]
            .into_iter()
            .flatten()
        {
            if let Some(&id) = names.directories.get(name) {
                push_once(&mut sorted.listings, id);
            }
        }
        sorted.picker_paths.push(relative);
    }
    sorted
}
