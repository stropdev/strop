//! Pure ranking over an immutable catalog snapshot, driven by one owned actor per
//! picker and the helper threads it starts with (#313). Query changes cancel CPU
//! work cooperatively; no thread per keystroke.
use crate::Catalog;
use std::io;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use strop_core::worker::{CancelReason, Completion, FailureKind, Outcome, Ticket};

mod chunk;
mod order;
mod pool;
mod terms;
pub use order::{tree_order, Priors};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Row {
    pub item: usize,
    pub score: u32,
    pub(crate) matches: Range<usize>,
}

impl Row {
    /// Unfiltered document symbols are displayed in producer order.
    pub fn listing(item: usize) -> Self {
        Self {
            item,
            score: 0,
            matches: 0..0,
        }
    }
}

/// Rows contain only indices and scores. Discarding a stale result never frees
/// thousands of per-row strings or highlight allocations on the editor thread.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Ranking {
    pub rows: Vec<Row>,
    pub(crate) columns: Vec<u32>,
    item_count: usize,
}
impl Ranking {
    pub fn columns(&self, row: &Row) -> &[u32] {
        &self.columns[row.matches.clone()]
    }
    pub(crate) fn item_count(&self) -> usize {
        self.item_count
    }
}
impl<'de> serde::Deserialize<'de> for Ranking {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        struct Wire {
            rows: Vec<Row>,
            columns: Vec<u32>,
            item_count: usize,
        }
        let wire = Wire::deserialize(deserializer)?;
        if wire.rows.iter().any(|row| {
            row.item >= wire.item_count
                || row.matches.start > row.matches.end
                || row.matches.end > wire.columns.len()
        }) {
            return Err(serde::de::Error::custom(
                "ranking contains an invalid item or match range",
            ));
        }
        Ok(Self {
            rows: wire.rows,
            columns: wire.columns,
            item_count: wire.item_count,
        })
    }
}

/// What the ranking pass is asked to do beyond the typed text. A query
/// evaluation replaces all of it.
#[derive(Debug, Clone, Default)]
pub struct RankSpec {
    /// The ranking needle when it differs from the raw input (0051:
    /// qualifiers never fuzzy-match paths — only the free text ranks).
    pub needle_override: Option<String>,
    pub mode: MatchMode,
    /// The query whose filters the ranking pass applies to each row
    /// (0109 §3.2d); None when the source already applied them.
    pub filter: Option<Arc<crate::query::SearchQuery>>,
}

impl RankSpec {
    /// The text that ranks when the field reads `typed`.
    pub fn needle<'a>(&'a self, typed: &'a str) -> &'a str {
        self.needle_override.as_deref().unwrap_or(typed)
    }
}

#[derive(Debug, Clone)]
pub enum MatchMode {
    Fuzzy(crate::query::CaseMode),
    Exact(Arc<crate::query::ContentExpr>, crate::query::CaseMode),
}

impl Default for MatchMode {
    fn default() -> Self {
        Self::Fuzzy(crate::query::CaseMode::default())
    }
}

#[derive(Clone)]
pub struct FilterRequest {
    pub catalog: Catalog,
    pub query: String,
    pub upstream_filtered: bool,
    /// Count of leading catalog items that survive any query and always
    /// rank first (e.g., RemoteHosts' `Connect to ssh://<target>` row).
    pub pinned_head: usize,
    /// Count of trailing catalog items that survive any query — pinned
    /// affordances like the remote picker's "Add a host…" (0.21.0 field
    /// report: filtering hid the only way to enter a new destination).
    /// Pinned rows score 0: real matches always rank above them.
    pub pinned_tail: usize,
    pub mode: MatchMode,
    /// Filters judged per row before scoring (0109 §3.2d): compiled once
    /// per pass, here, never on the input thread.
    pub filter: Option<Arc<crate::query::SearchQuery>>,
    /// The catalog's texts are paths: terms match the file name first and
    /// ties go to the shorter path (0093 §3.2).
    pub paths: bool,
    pub priors: Priors,
}

/// One pass on the calling thread: what the hermetic oracles and the
/// scoring benchmark call, and what the actor's chunked pass on its
/// helper threads must list exactly (`rank/chunk.rs`). Pattern parsing and
/// Unicode scratch allocation are per pass, not per candidate.
pub fn rank(
    request: &FilterRequest,
    cancelled: impl Fn() -> bool,
) -> Result<Option<Ranking>, crate::query::QueryDiagnostic> {
    chunk::rank_in(request, &cancelled, 1)
}

#[derive(serde::Serialize, serde::Deserialize)]
pub enum RankingEvent<K> {
    Completed(Completion<K, Ranking>),
    Stopped,
}
struct Work<K> {
    ticket: Ticket<K>,
    request: FilterRequest,
}
enum Message<K> {
    Filter(Work<K>),
    Retire(Box<crate::Picker>),
}

pub struct RankingWorker<K> {
    requests: mpsc::Sender<Message<K>>,
    latest: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
    _thread: std::thread::JoinHandle<()>,
}
impl<K: Send + 'static> RankingWorker<K> {
    pub fn start(emit: impl Fn(RankingEvent<K>) -> bool + Send + 'static) -> io::Result<Self> {
        let (requests, receiver) = mpsc::channel::<Message<K>>();
        let latest = Arc::new(AtomicU64::new(0));
        let closed = Arc::new(AtomicBool::new(false));
        let current = latest.clone();
        let stopping = closed.clone();
        let thread = std::thread::Builder::new()
            .name("picker-rank".into())
            .spawn(move || {
                // Keep the current catalog owned here between requests: dropping the
                // visible picker must not destroy a workspace's strings on the UI.
                let mut retained = Catalog::default();
                let mut helpers = pool::Pool::start();
                'actor: while let Ok(message) = receiver.recv() {
                    let mut work = match message {
                        Message::Filter(work) => work,
                        Message::Retire(picker) => {
                            drop(picker);
                            break;
                        }
                    };
                    while let Ok(message) = receiver.try_recv() {
                        if !emit(RankingEvent::Completed(Completion {
                            ticket: work.ticket,
                            outcome: Outcome::Cancelled(CancelReason::Superseded),
                        })) {
                            return;
                        }
                        work = match message {
                            Message::Filter(newer) => newer,
                            Message::Retire(picker) => {
                                drop(picker);
                                break 'actor;
                            }
                        };
                    }
                    retained = work.request.catalog.clone();
                    let request_id = work.ticket.request.get();
                    let stopping = stopping.clone();
                    let current = current.clone();
                    let cancelled: pool::Cancelled = Arc::new(move || {
                        stopping.load(Ordering::Acquire)
                            || current.load(Ordering::Acquire) != request_id
                    });
                    let chunks = helpers.chunks(work.request.catalog.len());
                    let request = work.request;
                    let outcome =
                        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            helpers.rank(request, cancelled, chunks)
                        })) {
                            Ok(Ok(pool::Ranked::Done(ranking))) => Outcome::Success(ranking),
                            Ok(Ok(pool::Ranked::Cancelled)) => {
                                Outcome::Cancelled(CancelReason::Superseded)
                            }
                            Ok(Err(diagnostic)) => {
                                Outcome::failed(FailureKind::Protocol, diagnostic.message)
                            }
                            Ok(Ok(pool::Ranked::Panicked)) | Err(_) => {
                                Outcome::failed(FailureKind::Panic, "picker ranking failed")
                            }
                        };
                    if !emit(RankingEvent::Completed(Completion {
                        ticket: work.ticket,
                        outcome,
                    })) {
                        return;
                    }
                }
                drop(retained);
                emit(RankingEvent::Stopped);
            })?;
        Ok(Self {
            requests,
            latest,
            closed,
            _thread: thread,
        })
    }
    /// Revoke the current CPU pass without enqueueing another catalog snapshot.
    pub fn cancel_pending(&self) {
        self.latest.fetch_add(1, Ordering::AcqRel);
    }
    pub fn submit(&self, ticket: Ticket<K>, request: FilterRequest) -> io::Result<()> {
        self.latest.store(ticket.request.get(), Ordering::Release);
        self.requests
            .send(Message::Filter(Work { ticket, request }))
            .map_err(|error| io::Error::other(format!("picker ranking worker stopped: {error}")))
    }
    pub fn retire(self, picker: crate::Picker) -> io::Result<()> {
        if let Err(mpsc::SendError(Message::Retire(picker))) =
            self.requests.send(Message::Retire(Box::new(picker)))
        {
            let handle = std::thread::Builder::new()
                .name("picker-reclaim".into())
                .spawn(move || drop(picker))?;
            reap_and_track_reclaim(handle);
        }
        Ok(())
    }
}

fn reap_and_track_reclaim(handle: std::thread::JoinHandle<()>) {
    use std::sync::{Mutex, OnceLock};
    static RECLAIM: OnceLock<Mutex<Vec<std::thread::JoinHandle<()>>>> = OnceLock::new();
    let pool = RECLAIM.get_or_init(|| Mutex::new(Vec::new()));
    {
        let mut guard = pool.lock().unwrap_or_else(|e| e.into_inner());
        guard.push(handle);
    }
    loop {
        let next = {
            let mut guard = pool.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .position(std::thread::JoinHandle::is_finished)
                .map(|pos| guard.swap_remove(pos))
        };
        let Some(thread) = next else { break };
        let _ = thread.join();
    }
}
impl<K> Drop for RankingWorker<K> {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        // Dropping the sole sender wakes recv; the actor drains/cancels accepted
        // requests and owns reclamation. No join or wait occurs here.
    }
}

#[cfg(test)]
mod chunk_tests;
#[cfg(test)]
mod corpus_tests;
