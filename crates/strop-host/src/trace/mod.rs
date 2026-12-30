//! The recorder: one opt-in diagnostic sink for all strop crates. Producers never perform file
//! I/O or wait for the writer; an incomplete trace is always reported as such.
//! Capture is bounded (total bytes, total events, per-record bytes) and every
//! finished file ends with an explicit terminal `TraceEnd` marker, so a capped
//! or failed capture can never be mistaken for a complete one. Forensic values
//! over the per-record cap travel as ordered `replay_chunk` runs (schema 3)
//! that the reader reassembles strictly — or refuses loudly.
mod privacy;
mod writer;

pub use privacy::without_content;
use strop_core::trace::{bounded, chunk};
pub use strop_core::trace::{
    excerpt, preview, Clock, ContentPolicy, EventKind, Limits, TraceOptions, MAX_CAPTURE_BYTES,
    MAX_CAPTURE_EVENTS, MAX_EXCERPT_BYTES, MAX_RECORD_BYTES, SCHEMA_VERSION, TERMINAL_RESERVE,
};
#[cfg(test)]
use strop_core::trace::{export, replay};

use parking_lot::Mutex;
use serde::Serialize;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, LazyLock};
use std::thread::JoinHandle;
use std::time::Instant;

static ACTIVE: LazyLock<Mutex<Option<Arc<Recorder>>>> = LazyLock::new(|| Mutex::new(None));
static ENABLED: AtomicBool = AtomicBool::new(false);
static CONTENT: AtomicBool = AtomicBool::new(false);
/// The active capture runs on the logical clock, and how far that clock has moved (ms).
static LOGICAL: AtomicBool = AtomicBool::new(false);
static LOGICAL_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, thiserror::Error)]
pub enum TraceError {
    #[error("a trace session is already active")]
    AlreadyActive,
    #[error("cannot create trace {path}: {source}")]
    Open {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot start trace writer: {0}")]
    Spawn(std::io::Error),
    #[error("incomplete trace: {0}")]
    Incomplete(String),
}

#[derive(Default)]
struct Failure {
    message: Mutex<Option<(Severity, String)>>,
}

/// How a capture ends short of complete. `Degraded` means the session
/// continued honestly — the file's terminal marker says incomplete — so
/// `finish` reports it but does not fail the editor's exit; `Fatal` means
/// durability was lost (writer I/O or a vanished writer) and the session's
/// reporting boundary must propagate the failure.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Severity {
    Degraded,
    Fatal,
}

impl Failure {
    fn degraded(&self, message: impl FnOnce() -> String) {
        self.set(Severity::Degraded, message);
    }
    fn fatal(&self, message: impl FnOnce() -> String) {
        self.set(Severity::Fatal, message);
    }
    fn set(&self, severity: Severity, message: impl FnOnce() -> String) {
        let mut failure = self.message.lock();
        if failure.is_none() {
            *failure = Some((severity, message()));
        }
    }
}

struct Record {
    kind: EventKind,
    elapsed_us: u128,
    fields: Vec<u8>,
}

/// Lifetime budgets bound retained records even if the writer never runs.
/// Field bytes exclude envelope overhead, so exhausting either budget proves
/// the file cannot fit. Keep one overflow witness for the writer's cap marker.
struct Admission {
    sender: Option<Sender<Record>>,
    remaining_events: u64,
    remaining_fields: usize,
}

impl Admission {
    fn new(sender: Sender<Record>, limits: Limits) -> Self {
        Self {
            sender: Some(sender),
            remaining_events: limits.events,
            remaining_fields: limits.bytes - TERMINAL_RESERVE,
        }
    }

    fn send(&mut self, record: Record, failure: &Failure) -> bool {
        let Some(sender) = self.sender.as_ref() else {
            return false;
        };
        let fields = record.fields.len();
        let capped = self.remaining_events == 0 || fields > self.remaining_fields;
        if sender.send(record).is_err() {
            failure.fatal(|| "capture writer unavailable".into());
            self.sender.take();
            return false;
        }
        self.remaining_events = self.remaining_events.saturating_sub(1);
        self.remaining_fields = self.remaining_fields.saturating_sub(fields);
        if capped {
            self.sender.take();
        }
        !capped
    }
}

impl Recorder {
    /// The `elapsed_us` of the next record: wall microseconds since the capture began, or
    /// under the logical clock the count of records stamped so far.
    fn stamp(&self) -> u128 {
        match self.clock {
            Clock::Wall => self.started.elapsed().as_micros(),
            Clock::Logical => u128::from(self.stamps.fetch_add(1, Ordering::Relaxed)),
        }
    }
}

struct Recorder {
    admission: Mutex<Admission>,
    failure: Arc<Failure>,
    started: Instant,
    clock: Clock,
    /// The logical clock's stamps so far (the `Logical` clock only).
    stamps: AtomicU64,
    content: bool,
    max_record: usize,
    /// Capture-owned output, resolved once outside the editor input path.
    path: Option<PathBuf>,
}

/// Owning lifetime of a trace. Explicit finish reports errors; Drop still drains.
#[tauten::must_finish]
pub struct TraceSession(Option<Capture>);

/// A running capture: what a [`TraceSession`] owns until it is closed.
struct Capture {
    recorder: Arc<Recorder>,
    worker: JoinHandle<()>,
}

fn open_capture(path: &Path, options: TraceOptions) -> Result<Capture, TraceError> {
    if !options.limits.valid() {
        return Err(TraceError::Incomplete("invalid capture limits".into()));
    }
    let mut open = OpenOptions::new();
    open.write(true).create_new(true);
    use std::os::unix::fs::OpenOptionsExt;
    open.mode(0o600);
    let file = open.open(path).map_err(|source| TraceError::Open {
        path: path.to_path_buf(),
        source,
    })?;
    let capture_path = path
        .canonicalize()
        .ok()
        .or_else(|| path.is_absolute().then(|| path.to_path_buf()));
    let (sender, receiver) = channel();
    let failure = Arc::new(Failure::default());
    let writer_failure = Arc::clone(&failure);
    let limits = options.limits;
    let worker = std::thread::Builder::new()
        .name("strop-trace".into())
        .spawn(move || writer::run(file, receiver, writer_failure, limits))
        .map_err(TraceError::Spawn)?;
    let recorder = Arc::new(Recorder {
        admission: Mutex::new(Admission::new(sender, limits)),
        failure,
        started: Instant::now(),
        clock: options.clock,
        stamps: AtomicU64::new(0),
        content: options.content == ContentPolicy::Full,
        max_record: limits.record_bytes,
        path: capture_path,
    });
    Ok(Capture { recorder, worker })
}

pub fn start(path: &Path, options: TraceOptions) -> Result<TraceSession, TraceError> {
    if !options.limits.valid() {
        return Err(TraceError::Incomplete("invalid capture limits".into()));
    }
    let mut active = ACTIVE.lock();
    if active.is_some() {
        return Err(TraceError::AlreadyActive);
    }
    let capture = open_capture(path, options)?;
    *active = Some(Arc::clone(&capture.recorder));
    CONTENT.store(options.content == ContentPolicy::Full, Ordering::Release);
    LOGICAL_MS.store(0, Ordering::Release);
    LOGICAL.store(options.clock == Clock::Logical, Ordering::Release);
    ENABLED.store(true, Ordering::Release);
    Ok(TraceSession(Some(capture)))
}

/// Start a trace session without publishing it to the process-global `ACTIVE`
/// slot, so unit tests of writer/chunking/cap mechanics cannot be polluted by
/// unrelated concurrent tests in the same crate binary.
#[cfg(test)]
pub(crate) fn start_isolated(
    path: &Path,
    options: TraceOptions,
) -> Result<TraceSession, TraceError> {
    open_capture(path, options).map(|capture| TraceSession(Some(capture)))
}

/// Unix timestamp in seconds sampled from a startup-minted [`tauten::cap::WallClock`].
pub fn wall_timestamp_secs(clock: &tauten::cap::WallClock) -> u64 {
    clock
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Start a trace session using a startup-minted [`tauten::cap::MonotonicClock`]
/// capability (#1187, TAU-S050).
pub fn start_with_clock(
    path: &Path,
    options: TraceOptions,
    clock: tauten::cap::MonotonicClock,
) -> Result<TraceSession, TraceError> {
    let _started = clock.now();
    start(path, options)
}

#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The active capture's own output file. Watch consumers suppress only
/// self-generated hints for this resource; user file changes keep their
/// ordinary freshness semantics. No filesystem work occurs at query time.
pub fn active_path() -> Option<PathBuf> {
    if !enabled() {
        return None;
    }
    ACTIVE
        .lock()
        .as_ref()
        .and_then(|capture| capture.path.clone())
}
#[inline]
pub fn capture_content() -> bool {
    enabled() && CONTENT.load(Ordering::Relaxed) && privacy::content_allowed()
}

/// Lazy producer: no payload construction or allocation when disabled.
pub fn record_with<T: Serialize>(kind: EventKind, fields: impl FnOnce() -> T) {
    if enabled() {
        record(kind, &fields());
    }
}

pub fn record<T: Serialize>(kind: EventKind, fields: &T) {
    if !enabled() {
        return;
    }
    let Some(recorder) = ACTIVE.lock().clone() else {
        return;
    };
    record_to(&recorder, kind, fields);
}

fn record_to<T: Serialize>(recorder: &Recorder, kind: EventKind, fields: &T) {
    // Serialize/stamp under admission ownership, never under a disk-write lock.
    let mut admission = recorder.admission.lock();
    if admission.sender.is_none() {
        return;
    }
    if recorder.failure.message.lock().is_some() {
        admission.sender.take();
        return;
    }
    let mut bytes = bounded::Bytes::new(recorder.max_record);
    if serde_json::to_writer(&mut bytes, fields).is_ok() {
        admission.send(
            Record {
                kind,
                elapsed_us: recorder.stamp(),
                fields: bytes.into_vec(),
            },
            &recorder.failure,
        );
        return;
    }
    // Only the explicitly enabled forensic substream may carry chunked values.
    if kind == EventKind::Replay && recorder.content {
        if let Some(chunks) = chunk::serialize(kind, fields, recorder.max_record) {
            for fields in chunks {
                if !admission.send(
                    Record {
                        kind: EventKind::ReplayChunk,
                        elapsed_us: recorder.stamp(),
                        fields,
                    },
                    &recorder.failure,
                ) {
                    break;
                }
            }
            return;
        }
    }
    recorder
        .failure
        .degraded(|| "record exceeds cap or cannot serialize".into());
    admission.sender.take();
}

/// End the capture visibly when honest continuation is impossible (a value
/// beyond even the assembled-value bound, a writer failure): no further
/// records are admitted and the terminal marker reports the capture
/// incomplete instead of silently shrinking.
fn mark_incomplete(message: &'static str) {
    let Some(recorder) = ACTIVE.lock().clone() else {
        return;
    };
    recorder.failure.degraded(|| message.into());
    recorder.admission.lock().sender.take();
    CONTENT.store(false, Ordering::Release);
}

impl TraceSession {
    #[cfg(test)]
    pub(crate) fn record<T: Serialize>(&self, kind: EventKind, fields: &T) {
        if let Some(capture) = &self.0 {
            record_to(&capture.recorder, kind, fields);
        }
    }

    pub fn finish(mut self) -> Result<(), TraceError> {
        let closed = self.close();
        // Emptied by `close`: forgetting it leaks nothing.
        core::mem::forget(self);
        closed
    }

    fn close(&mut self) -> Result<(), TraceError> {
        let Some(Capture { recorder, worker }) = self.0.take() else {
            return Ok(());
        };
        {
            let mut active = ACTIVE.lock();
            if active
                .as_ref()
                .is_some_and(|value| Arc::ptr_eq(value, &recorder))
            {
                ENABLED.store(false, Ordering::Release);
                CONTENT.store(false, Ordering::Release);
                LOGICAL.store(false, Ordering::Release);
                *active = None;
            }
        }
        recorder.admission.lock().sender.take();
        if worker.join().is_err() {
            recorder.failure.fatal(|| "writer thread panicked".into());
        }
        let failure = recorder.failure.message.lock().clone();
        match failure {
            Some((Severity::Fatal, error)) => Err(TraceError::Incomplete(error)),
            Some((Severity::Degraded, _)) | None => Ok(()),
        }
    }
}
impl Drop for TraceSession {
    fn drop(&mut self) {
        // Explicit finish is the reporting boundary. Drop guarantees durability
        // during unwinding without risking a second panic or corrupting the TUI.
        drop(self.close());
    }
}

/// `start` is process-global: every test that opens a session takes this turn first.
#[cfg(any(test, feature = "test-support"))]
pub static TRACE_TURN: Mutex<()> = Mutex::new(());

/// The recorder as an [`EventSink`](strop_core::trace::EventSink): what a buffer reports its
/// mutations to.
pub fn global_events() -> std::sync::Arc<dyn strop_core::trace::EventSink> {
    std::sync::Arc::new(GlobalEvents)
}

struct GlobalEvents;

impl strop_core::trace::EventSink for GlobalEvents {
    fn enabled(&self) -> bool {
        enabled()
    }
    fn capture_content(&self) -> bool {
        capture_content()
    }
    fn record(&self, kind: EventKind, fields: serde_json::Value) {
        record(kind, &fields);
    }
    fn active_path(&self) -> Option<PathBuf> {
        active_path()
    }
}

/// Move the logical clock on by `ms` (a script's `wait`): the editor's timers see the time a
/// wall clock would have shown. Nothing under the wall clock.
pub fn advance_logical_clock(ms: u64) {
    if LOGICAL.load(Ordering::Acquire) {
        LOGICAL_MS.fetch_add(ms, Ordering::AcqRel);
    }
}

/// How long `since` has been running, in microseconds, for a record that reports a duration:
/// zero under the logical clock, which reports no wall time.
pub fn elapsed_micros(since: Instant) -> u128 {
    if LOGICAL.load(Ordering::Acquire) {
        0
    } else {
        since.elapsed().as_micros()
    }
}

/// The recorder as a [`TapeSink`]: what a live `Tape` records into and reads the host clock from.
pub fn global_sink() -> std::rc::Rc<dyn strop_core::trace::TapeSink> {
    std::rc::Rc::new(GlobalSink {
        started: Instant::now(),
    })
}

struct GlobalSink {
    started: Instant,
}

impl strop_core::trace::TapeSink for GlobalSink {
    fn captures_content(&self) -> bool {
        capture_content()
    }
    fn record_node(&self, node: &strop_core::trace::replay::Node) {
        record(EventKind::Replay, node);
    }
    fn mark_incomplete(&self, message: &'static str) {
        mark_incomplete(message);
    }
    fn host_tick(&self) -> strop_core::trace::replay::Tick {
        if LOGICAL.load(Ordering::Acquire) {
            // one millisecond per sample, plus whatever a script's `wait` added
            return strop_core::trace::replay::Tick {
                monotonic_ms: LOGICAL_MS.fetch_add(1, Ordering::AcqRel).saturating_add(1),
                unix_seconds: strop_core::trace::LOGICAL_UNIX_SECONDS,
            };
        }
        strop_core::trace::replay::Tick {
            monotonic_ms: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            unix_seconds: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |duration| {
                    i64::try_from(duration.as_secs()).unwrap_or(i64::MAX)
                }),
        }
    }
}

#[cfg(test)]
mod tests;
