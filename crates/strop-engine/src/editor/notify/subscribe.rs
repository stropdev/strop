//! Subscription lifecycle: state, the in-process watcher thread, and the
//! checked read a guarded reload performs.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use strop_core::fs::notify::{NotifyConfig, Subscription};
use strop_core::id::DocumentId;
use strop_core::worker::{CancelReason, CancelToken, FailureKind, Outcome};
use strop_core::workspace::ResourceLocation;

use super::super::io::Opened;
use super::super::{Document, Editor};
use super::{NotifyQueue, Record, ReloadKey, SubscribedScope};
use crate::effect::{Class, EngineJob, Scope, TicketId};

/// How long one watcher poll waits; it also bounds how late the thread
/// notices it was stopped.
const WATCH_TICK: Duration = Duration::from_millis(25);

/// Registration, the live subscription and in-flight guarded reloads.
#[derive(Default)]
pub(crate) struct NotifyState {
    pub(crate) queue: Arc<NotifyQueue>,
    /// The live subscription identity; events stamped otherwise are dead.
    pub(crate) subscription: Option<Subscription>,
    /// The live subscription's root with its symlinks resolved.
    pub(super) root: Option<std::path::PathBuf>,
    pub(super) starting: Option<TicketId>,
    /// On readiness the actor takes over the start ticket's cancel handle.
    pub(super) actor: Option<strop_core::worker::CancelHandle>,
    pub(super) reloads: HashMap<strop_core::worker::WorkerId, ReloadKey>,
    pub(super) reloading: HashMap<DocumentId, strop_core::worker::WorkerId>,
    /// A hint raced a reload, or the reload beat the store receipt.
    /// One fresh observation is owed when the last of them settles.
    pub(super) reload_again: HashSet<DocumentId>,
}

impl NotifyState {
    /// A guarded reload is in flight: its result arrives on the io channel.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn reloading_any(&self) -> bool {
        !self.reloads.is_empty()
    }

    /// Whether native watching covers the scope (search baselines may
    /// trust hints instead of rescanning).
    pub(crate) fn push_coverage(&self) -> bool {
        self.subscription.is_some()
    }

    /// `:cd` cannot move the root until this launch settles.
    pub(crate) fn subscribing(&self) -> bool {
        self.starting.is_some()
    }
}

/// Observe and read one local file for a guarded reload: the same
/// checked observation/read family as open.
/// `None` means the resource vanished or stopped being a regular file —
/// an outcome, never a clobber.
pub(super) fn reload_run(
    local: &crate::editor::namespace::LocalFs,
    path: &std::path::Path,
    cancel: &CancelToken,
) -> Outcome<Option<Opened>> {
    if cancel.is_cancelled() {
        return Outcome::Cancelled(CancelReason::OwnerClosed);
    }
    let location = ResourceLocation::local(path.to_path_buf());
    let observed = match local.observe(cancel, std::slice::from_ref(&location)) {
        Ok(mut observations) => observations.pop().and_then(|located| located.value),
        Err(error) if error.kind == strop_core::workspace::operation::FsFailureKind::Cancelled => {
            return Outcome::Cancelled(CancelReason::OwnerClosed)
        }
        Err(error) => return Outcome::failed(FailureKind::Io, error.to_string()),
    };
    if observed.is_none_or(|observation| observation.kind != strop_core::workspace::EntryKind::File)
    {
        return Outcome::Success(None);
    }
    let read = match local.read(cancel, &location, strop_core::fs::Limits::DOCUMENT) {
        Ok(Some(read)) => read,
        Ok(None) => return Outcome::Success(None),
        Err(error) if error.kind == strop_core::workspace::operation::FsFailureKind::Cancelled => {
            return Outcome::Cancelled(CancelReason::OwnerClosed)
        }
        Err(error) => return Outcome::failed(FailureKind::Io, error.to_string()),
    };
    let writable = read
        .observation
        .permissions
        .is_none_or(|permissions| permissions.bits() & 0o222 != 0);
    Outcome::Success(Some(Opened {
        document: Document::new(strop_core::Buffer::from_read(
            path.to_path_buf(),
            read.rope,
            super::super::io::open::disk_stamp(&read.observation),
            read.canonical.clone(),
            writable,
        )),
        canonical: crate::files::FileTarget::Local(read.canonical),
    }))
}

/// The watcher thread's body: subscribe, settle onto the notify queue, then pump hints there
/// until stopped. It owns the host watcher handle.
fn watch(
    local: &crate::editor::namespace::LocalFs,
    scope: &ResourceLocation,
    queue: &NotifyQueue,
    trace_sink: &dyn strop_core::trace::EventSink,
    cancel: &CancelToken,
) -> Outcome<()> {
    let root = local
        .canonicalize(&scope.path)
        .unwrap_or_else(|_| scope.path.clone());
    let owned_trace = trace_sink.active_path().and_then(|path| {
        path.strip_prefix(&root)
            .ok()
            .map(|relative| strop_core::workspace::addr::uri::path_bytes(relative).to_vec())
    });
    let mut watcher = match local.start_watcher(scope, NotifyConfig::default()) {
        Ok(watcher) => watcher,
        Err(error) => return Outcome::failed(FailureKind::Unavailable, error),
    };
    let subscription = watcher.subscription();
    // Suppress the capture's own writes before even the first hints can land.
    queue.set_owned_trace(owned_trace.clone().map(|path| (subscription, path)));
    queue.push_record(Record::Settled(Outcome::Success(SubscribedScope {
        subscription,
        root,
        owned_trace,
    })));
    queue.wake();
    while !cancel.is_cancelled() {
        let events = match watcher.poll(WATCH_TICK) {
            Ok(events) => events,
            Err(error) => return Outcome::failed(FailureKind::Io, error),
        };
        let mut queued = false;
        for event in events {
            queued |= queue.push_event(event);
        }
        if queued {
            queue.wake();
        }
    }
    Outcome::Success(())
}

impl Editor {
    /// Only registration is pending. The worker owns the manager from the
    /// recursive registration walk through the last poll.
    pub(crate) fn start_notifications(&mut self) {
        if self.world.finishing
            || self.files.notify.subscribing()
            || self.files.notify.push_coverage()
        {
            return;
        }
        let id = match self.scheduler.issue(Scope::Session, Class::Read) {
            Ok(ticket) => ticket.id,
            Err(error) => {
                self.world.message = error.message;
                return;
            }
        };
        self.files.notify.starting = Some(id);
        // A new manager can reuse the same native identity. Give each launch
        // its own queue so late hints, overflow and failures stay retired.
        let trace_sink = self.trace_sink();
        let queue = Arc::new(NotifyQueue::with_trace_sink(trace_sink.clone()));
        if let Some(lane) = &self.lane {
            queue.connect(lane.clone());
        }
        self.files.notify.queue = queue.clone();
        let report = queue.clone();
        let scope = ResourceLocation::local(self.world.cwd.clone());
        let recorded = scope.clone();
        let local = self.files.filesystem.local().clone();
        let job = EngineJob::worker(
            "notify.start",
            &recorded,
            "fs-notify",
            move |outcome| {
                // Spawn, subscription and poll failures (including panics)
                // all reach the same recorded drain as readiness.
                if let Outcome::Failed { failure, .. } = outcome {
                    report.push_record(Record::Settled(Outcome::Failed {
                        failure,
                        partial: None,
                    }));
                    report.wake();
                }
            },
            move |cancel| watch(&local, &scope, &queue, &*trace_sink, &cancel),
        );
        self.launch_engine_job(id, job);
    }

    /// Finish can race registration. No wake is owed once the view closes,
    /// so cancel and end the slot here rather than waiting for a drain.
    pub(crate) fn stop_notifications(&mut self) {
        if let Some(id) = self.files.notify.starting.take() {
            debug_assert!(self.world.finishing);
            self.scheduler.cancel(id, CancelReason::Shutdown);
            let cancelled = Outcome::<()>::Cancelled(CancelReason::Shutdown);
            self.end_engine_ticket(id, &cancelled);
        }
        self.files.notify.actor = None;
        self.files.notify.subscription = None;
        self.files.notify.root = None;
    }
}
