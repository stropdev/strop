//! Real dirty/scratch draft checkpoint/recovery (0056 AR04 §5) — a
//! different product from session restore. Session metadata reopens files;
//! this module persists the unsaved BYTES of ordinary local dirty documents
//! and scratch drafts in private state storage, as coalesced immutable
//! cohort snapshots on a bounded worker queue (one in flight, one queued,
//! newest replaces the unwritten). Checkpointing never marks text clean;
//! the guarantee is the last COMPLETED durable checkpoint, and the three
//! clocks — applied revision, captured checkpoint, durable checkpoint —
//! stay separate. Remote/sensitive drafts persist only with explicit
//! session consent; memory-only mode persists nothing and says so.

mod comparison;
mod difference;
mod offer;
mod when;
pub(super) use when::checkpoint;
#[cfg(test)]
mod offer_tests;
mod record;
mod store;
mod surface;
#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-support"))]
pub(crate) use offer::fixture_inherited;
pub use record::{
    CohortHeader, DraftOrigin, DraftRecord, Snapshot, SourceObservation, WorkspaceBinding,
};
pub use store::StoredCohort;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::{FailureKind, Outcome, WorkerId};

use super::document::DocumentSource;
use super::Editor;

/// Persistence policy for draft recovery. `MemoryOnly` is honest: nothing
/// is written, and the status/explain surfaces say drafts are not durable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Policy {
    #[default]
    Automatic,
    MemoryOnly,
}

/// The worker's report back to the editor. Checkpoint payloads never carry
/// draft text; Loaded/Discarded carry the durable store's records.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RecoveryReport {
    Checkpoint(store::Published),
    Loaded(Option<Box<StoredCohort>>),
    Discarded(Box<StoredCohort>),
    /// Exact counts, or no comparison within the worker's budget.
    Compared(Option<(usize, usize)>),
}

/// One publication work item. Captures and deliberate discards share the
/// single in-flight slot so the checkpoint file has exactly one writer.
enum Publication {
    Capture {
        cohort: u64,
        captured_ms: u64,
        workspace: record::WorkspaceBinding,
        records: Vec<store::PendingRecord>,
    },
    Discard {
        stored: Box<StoredCohort>,
        index: usize,
    },
}

/// What the user asked the recovery store for; the load worker's
/// completion runs it (`:recover` surfaces are read-before-act).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SurfaceIntent {
    /// The startup read of drafts an earlier session left.
    Startup,
    List,
    Restore(usize),
    Discard(usize),
}

/// The numbers this session's scratch drafts are stored under: one per
/// document, in the order first captured, from 1. A number is never
/// forgotten, so it is never reused.
#[derive(Default)]
struct ScratchIds(HashMap<DocumentId, u64>);

impl ScratchIds {
    fn id_for(&mut self, document: DocumentId) -> u64 {
        let next = self.0.len() as u64 + 1;
        *self.0.entry(document).or_insert(next)
    }
}

/// One finished recovery job: a publication or a store read.
#[derive(Debug, Serialize, Deserialize)]
pub struct RecoveryDone {
    pub request: WorkerId,
    pub outcome: Outcome<RecoveryReport>,
}

/// The recovery jobs' way onto the scheduler's channel.
#[derive(Clone)]
pub(crate) struct RecoveryTx(crate::effect::EngineSender<super::events::EngineEvent>);
impl RecoveryTx {
    pub(crate) fn deliver(&self, done: RecoveryDone) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(
            &self.0,
            super::events::EngineEvent::Recovery(Box::new(done)),
        )
    }
}

/// Recovery bookkeeping: clocks, queue, consent and the last known
/// durable store contents. The durable checkpoint file itself is the
/// source of truth; these maps are this session's view of it.
pub(crate) struct RecoveryState {
    tx: RecoveryTx,
    pub policy: Policy,
    /// Session-scoped explicit consent to persist remote/sensitive drafts
    /// (0056 AR04 §5). Runtime-only by construction: no config layer can
    /// grant it, so a project config can never persist itself.
    pub(crate) consent_remote: bool,
    cohort: u64,
    in_flight: Option<WorkerId>,
    queued: Option<Publication>,
    loading: Option<WorkerId>,
    /// Revisions the latest capture holds (captured checkpoint clock).
    captured: HashMap<DocumentId, BufferRevision>,
    /// Revisions the last completed publication holds (durable clock).
    durable: HashMap<DocumentId, BufferRevision>,
    durable_cohort: Option<(u64, u64)>,
    over_bound: Vec<(DocumentId, u64)>,
    scratch_ids: ScratchIds,
    pub(crate) last_error: Option<String>,
    announced: bool,
    pub(crate) loaded: Option<StoredCohort>,
    intent: Option<SurfaceIntent>,
    /// Drafts an earlier session left, carried into every publication
    /// until recovered or deleted (see `offer.rs`).
    pub(crate) prior: Vec<offer::Inherited>,
    /// The startup read is in flight: publishing now would overwrite the
    /// earlier session's checkpoint before it is read.
    reading_prior: bool,
    /// `prior` lost a draft: the next publication must drop it.
    prior_changed: bool,
    /// The open recovery offer (a modal card).
    pub(crate) offer: Option<offer::Offer>,
}

impl RecoveryState {
    pub(crate) fn new(events: crate::effect::EngineSender<super::events::EngineEvent>) -> Self {
        Self {
            tx: RecoveryTx(events),
            policy: Policy::Automatic,
            consent_remote: false,
            cohort: 0,
            in_flight: None,
            queued: None,
            loading: None,
            captured: HashMap::new(),
            durable: HashMap::new(),
            durable_cohort: None,
            over_bound: Vec::new(),
            scratch_ids: ScratchIds::default(),
            last_error: None,
            announced: false,
            loaded: None,
            intent: None,
            prior: Vec::new(),
            reading_prior: false,
            prior_changed: false,
            offer: None,
        }
    }
}

impl RecoveryState {
    pub(crate) fn pending(&self) -> bool {
        self.in_flight.is_some()
            || self.loading.is_some()
            || self
                .offer
                .and_then(|offer| offer.comparison.request())
                .is_some()
    }
    pub(crate) fn write_pending(&self, request: WorkerId) -> bool {
        self.in_flight == Some(request)
    }
}

/// The status/explain view (0056 AR04 §5): policy, the durable watermark,
/// queue state, consent and failures — never a bare "enabled" flag.
pub(crate) struct RecoveryStatus {
    pub memory_only: bool,
    pub durable_cohort: Option<(u64, u64)>,
    pub durable_records: usize,
    pub in_flight: bool,
    pub queued: bool,
    pub consent_remote: bool,
    pub over_bound: Vec<(DocumentId, u64)>,
    pub last_error: Option<String>,
}

impl Editor {
    /// Persistence is real only when policy, session mode and a private
    /// state directory all allow it; anything else is memory-only.
    pub(crate) fn recovery_persistent(&self) -> bool {
        self.files.recovery.policy == Policy::Automatic
            && self.world.session_policy == crate::session::SessionPolicy::Automatic
            && self.world.state_dir.is_some()
    }

    pub(crate) fn recovery_memory_only(&self) -> bool {
        !self.recovery_persistent()
    }

    /// Default coverage (0056 AR04 §5): ordinary local dirty documents and
    /// scratch drafts. Remote drafts need explicit session consent;
    /// surfaces, terminals and generated collections are never
    /// substitute source backups and stay out.
    fn recovery_doc_eligible(&self, doc: &super::Document) -> bool {
        if !doc.buf().is_dirty() {
            return false;
        }
        match &doc.source {
            DocumentSource::File => doc.buf().path.is_some(),
            DocumentSource::Scratch => true,
            DocumentSource::Remote(_) => crate::world::privacy::persistence_admitted(
                &self.effect_policy(),
                crate::world::privacy::EffectTarget::Ssh,
            ),
            _ => false,
        }
    }

    /// The latest capture is stale when an eligible draft moved past it or
    /// a captured draft left eligibility (saved, closed, consent revoked).
    fn recovery_stale(&self) -> bool {
        if self.files.recovery.prior_changed {
            return true;
        }
        // The verified staleness decisions (0057 VF18,
        // strop_core::cohortguard): an eligible draft whose live revision
        // moved past its capture republishes; a captured draft that
        // closed or left eligibility (a confirmed save makes it clean)
        // retires from the next cohort.
        for (id, doc) in self.world.docs.iter() {
            if self.recovery_doc_eligible(doc)
                && !strop_core::cohortguard::capture_is_current(
                    self.files
                        .recovery
                        .captured
                        .get(&id)
                        .map(|revision| revision.get()),
                    doc.buf().revision().get(),
                )
            {
                return true;
            }
        }
        self.files.recovery.captured.keys().any(|id| {
            let doc = self.world.docs.get(*id);
            strop_core::cohortguard::retained_is_stale(
                doc.is_some(),
                doc.is_some_and(|doc| self.recovery_doc_eligible(doc)),
            )
        })
    }

    /// Coalesced capture trigger after input and job events. Cheap when
    /// nothing changed: a revision comparison per open document.
    pub(crate) fn recovery_after_event(&mut self) {
        if !self.recovery_persistent()
            || self.files.recovery.reading_prior
            || !self.recovery_stale()
        {
            return;
        }
        let publication = self.build_capture();
        self.recovery_publish(publication);
    }

    /// A confirmed save retires only the checkpoint it supersedes: the
    /// staleness rule republishes the cohort without the now-clean draft,
    /// and edits after the saved snapshot stay captured (0056 AR04 §5).
    pub(crate) fn recovery_note_saved(&mut self) {
        self.recovery_after_event();
    }

    /// Orderly close/EOF (0056 AR04 §5): input is already quiesced by the
    /// finishing flag; checkpoint eligible drafts before owned services
    /// close. Not a save: failure is reported, never auto-written.
    pub(crate) fn recovery_on_finish(&mut self) {
        if self.recovery_persistent() && self.recovery_stale() {
            let publication = self.build_capture();
            self.recovery_publish(publication);
        }
    }

    /// `:cd` moves the session to another project's checkpoint file; it
    /// waits for the present file's reads and writes to finish.
    pub(crate) fn recovery_can_move(&self) -> bool {
        !self.files.recovery.pending()
            && self.files.recovery.queued.is_none()
            && !self.files.recovery.reading_prior
    }

    /// Before the root changes: take this session's drafts out of the old
    /// project's checkpoint, so a later session there is not offered text
    /// that went on living elsewhere. Drafts an earlier session left
    /// there stay.
    pub(crate) fn recovery_leave_project(&mut self) {
        if !self.recovery_persistent()
            || (self.files.recovery.captured.is_empty() && self.files.recovery.durable.is_empty())
        {
            return;
        }
        self.files.recovery.cohort =
            strop_core::cohortguard::next_cohort(self.files.recovery.cohort);
        let records = self
            .files
            .recovery
            .prior
            .iter()
            .filter_map(|inherited| {
                Some(store::PendingRecord {
                    document: inherited.record.document,
                    origin: inherited.record.origin.clone(),
                    revision: inherited.record.revision,
                    source: store::RecordSource::Inherited(inherited.record.source),
                    text: inherited.text.clone()?,
                })
            })
            .collect();
        let publication = Publication::Capture {
            cohort: self.files.recovery.cohort,
            captured_ms: self.world.tape.now().unix_ms(),
            workspace: self.recovery_workspace(),
            records,
        };
        // The checkpoint path is fixed here, while the root is the old one.
        self.start_recovery_publication(publication);
    }

    /// After the root changed: nothing known about the old file describes
    /// the new one. Read the drafts already there before publishing this
    /// session's into it (the read's completion republishes).
    pub(crate) fn recovery_enter_project(&mut self) {
        self.dismiss_recovery_offer();
        let recovery = &mut self.files.recovery;
        recovery.captured.clear();
        recovery.durable.clear();
        recovery.durable_cohort = None;
        recovery.over_bound.clear();
        recovery.loaded = None;
        recovery.intent = None;
        recovery.prior.clear();
        recovery.prior_changed = false;
        recovery.announced = false;
        self.recovery_read_prior();
    }

    fn build_capture(&mut self) -> Publication {
        // The verified watermark step (0057 VF18): cohorts strictly increase.
        self.files.recovery.cohort =
            strop_core::cohortguard::next_cohort(self.files.recovery.cohort);
        let cohort = self.files.recovery.cohort;
        let eligible: Vec<(DocumentId, BufferRevision)> = self
            .world
            .docs
            .iter()
            .filter(|(_, doc)| self.recovery_doc_eligible(doc))
            .map(|(id, doc)| (id, doc.buf().revision()))
            .collect();
        let mut records = Vec::with_capacity(eligible.len());
        let mut captured = HashMap::with_capacity(eligible.len());
        for (id, revision) in eligible {
            let Some(doc) = self.world.docs.get(id) else {
                continue;
            };
            let origin = match &doc.source {
                DocumentSource::File => {
                    let Some(path) = doc.buf().path.clone() else {
                        continue;
                    };
                    DraftOrigin::LocalFile {
                        path: path.clone(),
                        canonical: doc.buf().file_identity().map(std::path::Path::to_owned),
                    }
                }
                DocumentSource::Remote(source) => DraftOrigin::RemoteFile {
                    label: source.file.to_string(),
                },
                _ => DraftOrigin::Scratch {
                    id: self.files.recovery.scratch_ids.id_for(id),
                },
            };
            let source = store::RecordSource::Live(match &origin {
                DraftOrigin::LocalFile { path, .. } => Some(path.clone()),
                _ => None,
            });
            records.push(store::PendingRecord {
                document: id,
                origin,
                revision,
                source,
                text: doc.buf().snapshot(),
            });
            captured.insert(id, revision);
        }
        // An earlier session's drafts ride along until resolved; a rope
        // clone, never a copy of the text.
        for inherited in &self.files.recovery.prior {
            let Some(text) = &inherited.text else {
                continue;
            };
            records.push(store::PendingRecord {
                document: inherited.record.document,
                origin: inherited.record.origin.clone(),
                revision: inherited.record.revision,
                source: store::RecordSource::Inherited(inherited.record.source),
                text: text.clone(),
            });
        }
        self.files.recovery.prior_changed = false;
        self.files.recovery.captured = captured;
        Publication::Capture {
            cohort,
            captured_ms: self.world.tape.now().unix_ms(),
            workspace: self.recovery_workspace(),
            records,
        }
    }

    /// The local workspace's binding epoch: registry incarnation, so a
    /// reconnect/rebind is distinguishable from the checkpoint's world.
    fn recovery_workspace(&self) -> record::WorkspaceBinding {
        let incarnation = self
            .world
            .workspaces
            .iter()
            .find(|(_, context)| context.filesystem == strop_core::workspace::Filesystem::Local)
            .map_or(0, |(_, context)| context.incarnation);
        record::WorkspaceBinding {
            filesystem: strop_core::workspace::Filesystem::Local,
            root: Some(self.world.cwd.clone()),
            incarnation,
        }
    }

    /// The bounded queue: one publication in flight, one queued, and the
    /// newest capture replaces the unwritten queued one.
    fn recovery_publish(&mut self, publication: Publication) {
        if self.files.recovery.in_flight.is_some() {
            self.files.recovery.queued = Some(publication);
        } else {
            self.start_recovery_publication(publication);
        }
    }

    fn start_recovery_publication(&mut self, publication: Publication) {
        let Some(base) = self.world.state_dir.clone() else {
            return;
        };
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Write)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.world.message = error.message;
                return;
            }
        };
        let request = issued.id;
        self.files.recovery.in_flight = Some(request);
        let path = store::checkpoint_path(&base, &self.world.cwd);
        let local = self.files.filesystem.local().clone();
        let tx = self.files.recovery.tx.clone();
        let job =
            crate::effect::EngineJob::spawning("io.recovery", &request, move |runtime, failure| {
                if let Some(failure) = failure {
                    tx.deliver(RecoveryDone {
                        request,
                        outcome: Outcome::failed(failure.kind, failure.message),
                    });
                    return None;
                }
                Some(strop_core::worker::spawn_with(
                    runtime,
                    "strop-recovery",
                    move |outcome| {
                        tx.deliver(RecoveryDone { request, outcome });
                    },
                    move |_| match publication {
                        Publication::Capture {
                            cohort,
                            captured_ms,
                            workspace,
                            records,
                        } => {
                            match store::publish_cohort(
                                local.as_port(),
                                &path,
                                cohort,
                                captured_ms,
                                workspace,
                                records,
                            ) {
                                Ok(published) => {
                                    Outcome::Success(RecoveryReport::Checkpoint(published))
                                }
                                Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
                            }
                        }
                        Publication::Discard { stored, index } => {
                            match store::discard(local.as_port(), &path, &stored, index) {
                                Ok(kept) => {
                                    Outcome::Success(RecoveryReport::Discarded(Box::new(kept)))
                                }
                                Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
                            }
                        }
                    },
                ))
            })
            .key_only();
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.world.tape);
    }

    /// Recovery store reads: explicit surface/restore/discard requests.
    /// The newest intent replaces an unanswered one.
    pub(crate) fn request_recovery_load(&mut self, intent: SurfaceIntent) {
        self.files.recovery.intent = Some(intent);
        if !self.recovery_persistent() {
            // Memory-only is honest: there is no store to read.
            self.finish_recovery_load(None);
            return;
        }
        if self.files.recovery.loading.is_some() {
            return;
        }
        let Some(base) = self.world.state_dir.clone() else {
            self.finish_recovery_load(None);
            return;
        };
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.world.message = error.message;
                return;
            }
        };
        let request = issued.id;
        self.files.recovery.loading = Some(request);
        let path = store::checkpoint_path(&base, &self.world.cwd);
        let local = self.files.filesystem.local().clone();
        let tx = self.files.recovery.tx.clone();
        let job = crate::effect::EngineJob::spawning(
            "io.recovery.load",
            &request,
            move |runtime, failure| {
                if let Some(failure) = failure {
                    tx.deliver(RecoveryDone {
                        request,
                        outcome: Outcome::failed(failure.kind, failure.message),
                    });
                    return None;
                }
                Some(strop_core::worker::spawn_with(
                    runtime,
                    "strop-recovery-load",
                    move |outcome| {
                        tx.deliver(RecoveryDone { request, outcome });
                    },
                    move |_| match store::load(local.as_port(), &path) {
                        Ok(stored) => {
                            Outcome::Success(RecoveryReport::Loaded(stored.map(Box::new)))
                        }
                        Err(error) => Outcome::failed(FailureKind::Io, error.to_string()),
                    },
                ))
            },
        )
        .key_only();
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.world.tape);
    }

    /// The scheduler-channel completion (0056 AR04 §5): durable watermarks
    /// move only on a completed publication; failures reach status/explain.
    pub(crate) fn handle_recovery(&mut self, done: RecoveryDone) {
        super::trace::services::recovery(&*self.scheduler.trace_sink, &done);
        if self
            .files
            .recovery
            .offer
            .and_then(|offer| offer.comparison.request())
            == Some(done.request)
        {
            comparison::deliver(self, done);
            return;
        }
        let RecoveryDone { request, outcome } = done;
        if !self.end_engine_ticket(request, &outcome) {
            return;
        }
        if self.files.recovery.in_flight == Some(request) {
            self.finish_publication(outcome);
            return;
        }
        if self.files.recovery.loading == Some(request) {
            self.files.recovery.loading = None;
            match outcome {
                Outcome::Success(RecoveryReport::Loaded(stored)) => {
                    self.finish_recovery_load(stored.map(|stored| *stored))
                }
                Outcome::Failed { failure, .. } => {
                    self.files.recovery.last_error = Some(failure.message.clone());
                    // An unreadable earlier checkpoint must not stall
                    // this session's own publications.
                    if std::mem::take(&mut self.files.recovery.reading_prior) {
                        self.recovery_after_event();
                    }
                    // A failed read must not replay a stale restore/discard
                    // intent against the next successful load.
                    self.files.recovery.intent = None;
                    self.world.message = format!("recovery read failed: {}", failure.message);
                }
                _ => {}
            }
        }
    }

    fn finish_publication(&mut self, outcome: Outcome<RecoveryReport>) {
        self.files.recovery.in_flight = None;
        match outcome {
            Outcome::Success(RecoveryReport::Checkpoint(published)) => {
                self.files.recovery.durable = published
                    .records
                    .iter()
                    .filter(|record| record.captured)
                    .map(|record| (record.document, record.revision))
                    .collect();
                self.files.recovery.durable_cohort =
                    Some((published.cohort, published.captured_ms));
                self.files.recovery.over_bound = published.over_bound;
                self.files.recovery.last_error = None;
                if self.files.recovery.over_bound.is_empty() {
                    self.files.recovery.announced = false;
                } else if !self.files.recovery.announced {
                    self.files.recovery.announced = true;
                    self.world.message =
                        "a draft exceeds the 16 MiB recovery limit — not durable (see :recover)"
                            .into();
                }
            }
            Outcome::Success(RecoveryReport::Discarded(kept)) => {
                // a deliberately discarded earlier-session draft must not
                // ride back in with the next publication
                self.dismiss_recovery_offer();
                self.files.recovery.prior.retain(|draft| {
                    kept.header
                        .records
                        .iter()
                        .any(|record| draft.same_draft(record))
                });
                self.files.recovery.durable.retain(|document, _| {
                    kept.header
                        .records
                        .iter()
                        .any(|record| record.document == *document)
                });
                self.files.recovery.loaded = Some(*kept);
                self.files.recovery.announced = false;
                self.world.message =
                    "discarded the recovery record — its draft bytes are gone".into();
                self.reopen_recovery_surface();
            }
            Outcome::Failed { failure, .. } => {
                self.files.recovery.last_error = Some(failure.message.clone());
                // The failed capture is not durable: rewind the captured
                // clock to the durable one so the next event retries
                // instead of believing unsaved bytes are safe.
                self.files.recovery.captured = self.files.recovery.durable.clone();
                if !self.files.recovery.announced {
                    self.files.recovery.announced = true;
                    self.world.message = format!("draft checkpoint failed: {}", failure.message);
                }
            }
            _ => {}
        }
        if let Some(queued) = self.files.recovery.queued.take() {
            self.start_recovery_publication(queued);
        }
    }

    pub(crate) fn recovery_queue_discard(&mut self, stored: StoredCohort, index: usize) {
        self.recovery_publish(Publication::Discard {
            stored: Box::new(stored),
            index,
        });
    }

    pub(crate) fn recovery_set_remote_consent(&mut self, granted: bool) {
        self.files.recovery.consent_remote = granted;
        // Granting makes remote drafts eligible; revoking retires them
        // from the next published cohort.
        self.recovery_after_event();
    }

    pub(crate) fn recovery_status(&self) -> RecoveryStatus {
        RecoveryStatus {
            memory_only: self.recovery_memory_only(),
            durable_cohort: self.files.recovery.durable_cohort,
            durable_records: self.files.recovery.durable.len(),
            in_flight: self.files.recovery.in_flight.is_some(),
            queued: self.files.recovery.queued.is_some(),
            consent_remote: self.files.recovery.consent_remote,
            over_bound: self.files.recovery.over_bound.clone(),
            last_error: self.files.recovery.last_error.clone(),
        }
    }
}
