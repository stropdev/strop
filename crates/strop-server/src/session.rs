//! The session: one running editor and the one loop every driver runs
//! (docs/specs/session.md). A presentation sends [`Request`]s, asks for a
//! [`Turn`], does what the turn's host outputs say, and paints when a frame
//! is due. The terminal calls it in process, `--ui-stdio` serves it over a
//! pipe, headless scripts and the benchmark are drivers over the same type;
//! none has its own event channel, idle policy or shutdown order.
//!
//! One thread owns a session: the one that creates it calls every method.
//! Other threads hold a [`RequestSender`] or deliver completions through the
//! editor's own channel; both wake the owner.
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use strop_engine::editor::{
    events::{
        channel, Completion, Event, EventReceiver, EventSender, RecvTimeoutError, Request,
        RequestSender, StdinSink, TryRecvError, EVENTS_PER_TURN, QUIESCENCE_POLL, TURN_BUDGET,
    },
    frontend::HostOutputs,
    trace::drive::Action,
    Editor,
};
use strop_view::Painter;

use crate::lane::AppLane;

/// How often an animation repaints, and how long a retiring completion
/// provider is polled.
pub(crate) const FRAME_INTERVAL: Duration = Duration::from_millis(16);

/// How long [`Session::shutdown`] waits for accepted work to settle.
const SETTLE_LIMIT: Duration = Duration::from_secs(30);

/// How events reach the reducer.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Delivery {
    /// Every event is recorded on the tape before it is applied.
    #[default]
    Recorded,
    /// Benchmarks that isolate reducer cost, without after-event services.
    ReducerOnly,
}

impl Delivery {
    /// Apply `event` to `editor` the way this delivery says.
    pub fn apply(self, editor: &mut Editor, event: Event) -> io::Result<HostOutputs> {
        match self {
            Self::Recorded => {
                editor.recorded_action(Action::Event(event), editor.tape().sample_tick())?;
            }
            Self::ReducerOnly => editor.handle_app_event(event),
        }
        Ok(editor.host_outputs())
    }
}

/// How one turn went.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Step {
    /// An event was applied; call `turn` again.
    Applied,
    /// Nothing was queued.
    Idle,
    /// The turn's budget (32 events or 2 ms) is used: paint a frame.
    Finished,
    /// Every `RequestSender` is gone. What that means is the driver's choice.
    InputClosed,
}

/// The result of one `turn`: how it went, and what the engine asks of the
/// host because of the event it applied.
#[derive(Debug, PartialEq, Eq)]
pub struct Turn {
    pub step: Step,
    pub host: HostOutputs,
}

/// What to do when nothing is queued: any wake owed to the completion
/// provider, then how long to sleep.
#[derive(Debug, PartialEq, Eq)]
pub struct Idle {
    /// The host outputs of the wake that was delivered, if one was owed.
    pub woken: Option<HostOutputs>,
    /// Sleep this long, or until woken; `None` sleeps until an event arrives.
    pub wait: Option<Duration>,
}

/// A frame that is due. Captured before painting: painting advances the
/// logical tape clock and the animation may expire during it.
#[derive(Clone, Copy, Debug)]
pub struct FrameDue {
    animated: bool,
}

/// The events one turn has applied so far.
struct Window {
    start: Instant,
    processed: usize,
    /// The last call returned `Applied`, so the next continues this turn.
    open: bool,
}

struct SessionClock(Instant);

impl strop_core::clock::Clock for SessionClock {
    fn monotonic(&self) -> Duration {
        self.0.elapsed()
    }
}

pub struct Session {
    editor: Editor,
    app: EventReceiver,
    clock: SessionClock,
    /// The lane the editor was connected to; the stdin reader delivers through a clone.
    app_tx: EventSender,
    /// Requests from the presentation; `None` for a scripted driver, which
    /// applies its own requests.
    input: Option<EventReceiver>,
    delivery: Delivery,
    pub(crate) painter: Painter,
    /// The facts of the last frame drawn, from its `View`.
    facts: crate::frame_capture::FrameFacts,
    window: Window,
    redraw: bool,
    painted_animation: bool,
    animation_due: Option<Instant>,
    resize: Option<(u16, u16)>,
}

impl Session {
    /// A session a presentation drives: it sends requests through the
    /// returned sender, and `turn` reports `InputClosed` once every clone is
    /// dropped. The calling thread becomes the session's owner.
    pub fn live(mut editor: Editor) -> (Self, RequestSender) {
        editor.set_worker_runtime(strop_host::worker::runtime());
        editor.set_process_port(strop_host::process::port());
        editor.set_local_fs(strop_host::fs::local_fs_port());
        editor.set_lsp_host(strop_host::lsp::host_port());
        editor.set_trace_sink(strop_host::trace::global_events());
        if !editor.tape().is_replay() {
            editor.set_tape_sink(strop_host::trace::global_sink());
        }
        let (app_tx, app) = channel();
        let (input_tx, input) = channel();
        editor.connect_events(Arc::new(AppLane::new(app_tx.clone())));
        let session = Self::new(editor, app, app_tx, Some(input), Delivery::Recorded);
        (session, input_tx.into_requests())
    }

    /// A session a script or a benchmark drives: it applies requests
    /// itself, with [`Session::apply`].
    pub fn scripted(editor: Editor, delivery: Delivery) -> Self {
        Self::scripted_with_sender(editor, delivery).0
    }

    /// [`Session::scripted`], and the sender workers deliver completions
    /// with, for a benchmark that queues an event itself.
    pub fn scripted_with_sender(mut editor: Editor, delivery: Delivery) -> (Self, EventSender) {
        editor.set_worker_runtime(strop_host::worker::runtime());
        editor.set_process_port(strop_host::process::port());
        editor.set_local_fs(strop_host::fs::local_fs_port());
        editor.set_lsp_host(strop_host::lsp::host_port());
        editor.set_trace_sink(strop_host::trace::global_events());
        let (app_tx, app) = channel();
        editor.connect_events(Arc::new(AppLane::new(app_tx.clone())));
        (
            Self::new(editor, app, app_tx.clone(), None, delivery),
            app_tx,
        )
    }

    fn new(
        editor: Editor,
        app: EventReceiver,
        app_tx: EventSender,
        input: Option<EventReceiver>,
        d: Delivery,
    ) -> Self {
        Self {
            editor,
            app,
            clock: SessionClock(Instant::now()),
            app_tx,
            input,
            delivery: d,
            painter: Painter::new(),
            facts: Default::default(),
            window: Window {
                start: Instant::now(),
                processed: 0,
                open: false,
            },
            redraw: true,
            painted_animation: false,
            animation_due: None,
            resize: None,
        }
    }

    /// The editor, for scripted drivers and tools that look at its state.
    /// A presentation does not read the editor: it reads host outputs.
    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    /// The editor, for scripted drivers and benchmarks that set it up.
    pub fn editor_mut(&mut self) -> &mut Editor {
        &mut self.editor
    }

    /// The focused document's title, safe for both the terminal and the bridge.
    pub fn window_title(&self) -> strop_bridge::Title {
        let (name, dirty) = strop_engine::editor::paint_view::window_title(&self.editor);
        strop_bridge::Title::new(&name, dirty)
    }

    /// Where the standard input stream goes, when the editor reads it.
    pub fn stdin_sink(&self) -> Option<StdinSink> {
        self.editor
            .stdin_streaming()
            .then(|| StdinSink::new(self.app_tx.clone()))
    }

    /// The interrupt a terminal reader raises on the user's interrupt key.
    pub fn interrupt(&self) -> strop_engine::editor::interrupt::Interrupt {
        self.editor.interrupt()
    }

    /// What the engine asks of the host as things stand: the state fields,
    /// and any one-shot output not yet reported.
    pub fn host_outputs(&mut self) -> HostOutputs {
        self.editor.host_outputs()
    }

    /// Apply at most one event: a request before any completion. The
    /// presentation performs the step's one-shot outputs before it calls
    /// `turn` again.
    pub fn turn(&mut self, now: Instant) -> io::Result<Turn> {
        if !self.window.open {
            self.window = Window {
                start: now,
                processed: 0,
                open: false,
            };
        }
        let live = self.input.is_some();
        if self.window.processed >= EVENTS_PER_TURN
            || (self.window.processed != 0 && now.duration_since(self.window.start) >= TURN_BUDGET)
            || (live && self.editor.should_quit())
        {
            return Ok(self.ended(Step::Finished));
        }
        let event = match self.input.as_ref().map(EventReceiver::try_recv) {
            Some(Ok(event)) => Some(event),
            Some(Err(TryRecvError::Disconnected)) => {
                return Ok(self.ended(Step::InputClosed));
            }
            _ => self.app.try_recv().ok(),
        };
        let Some(event) = event else {
            let step = if self.window.processed == 0 {
                Step::Idle
            } else {
                Step::Finished
            };
            return Ok(self.ended(step));
        };
        if let Event::Request(Request::Resize { columns, rows }) = event {
            self.resize = Some((columns, rows));
        }
        if self.delivery == Delivery::Recorded
            && matches!(event, Event::Completion(Completion::Notify))
            && self.editor.notify_wake_is_noop()
        {
            // an empty wake: nothing to record, nothing to paint
            self.window.processed += 1;
            self.window.open = true;
            return Ok(Turn {
                step: Step::Applied,
                host: self.editor.host_outputs(),
            });
        }
        let host = self.delivery.apply(&mut self.editor, event)?;
        if live {
            self.editor.trace_state();
        }
        self.window.processed += 1;
        self.window.open = true;
        self.redraw = true;
        Ok(Turn {
            step: Step::Applied,
            host,
        })
    }

    fn ended(&mut self, step: Step) -> Turn {
        self.window.open = false;
        Turn {
            step,
            host: self.editor.host_outputs(),
        }
    }

    /// Record and apply one request now, ahead of anything queued: a
    /// scripted driver's input.
    pub fn apply(&mut self, action: Action) -> io::Result<HostOutputs> {
        self.editor
            .recorded_action(action, self.editor.tape().sample_tick())?;
        self.redraw = true;
        Ok(self.editor.host_outputs())
    }

    /// Record and apply one event now, ahead of anything queued.
    pub fn apply_event(&mut self, event: impl Into<Event>) -> io::Result<HostOutputs> {
        self.redraw = true;
        self.delivery.apply(&mut self.editor, event.into())
    }

    /// Wait up to `wait` for one event from a worker, without applying it.
    pub fn recv(&mut self, wait: Duration) -> Result<Event, WaitError> {
        self.app
            .recv_timeout_with(wait, &self.clock)
            .map_err(WaitError::from)
    }

    /// Wait up to `wait` for one event from a worker and apply it.
    pub fn wait(&mut self, wait: Duration) -> Result<HostOutputs, WaitError> {
        let event = self.recv(wait)?;
        self.apply_event(event).map_err(WaitError::Failed)
    }

    /// How events reach the reducer from now on.
    pub fn set_delivery(&mut self, delivery: Delivery) {
        self.delivery = delivery;
    }

    /// The idle step: deliver the completion wake the retiring provider is
    /// owed, and say how long to sleep. The caller sleeps; a retained unpark
    /// token closes the queue-empty and park race, and the last request
    /// sender's drop unparks too.
    pub fn idle(&mut self, now: Instant) -> io::Result<Idle> {
        let woken = self.completion_wake()?;
        Ok(Idle {
            woken,
            wait: self.next_wake(now),
        })
    }

    /// [`Session::idle`] while no client is attached: no frame is due, so only a retiring
    /// completion provider sets a deadline (`SESS-12`).
    pub fn idle_detached(&mut self) -> io::Result<Idle> {
        let woken = self.completion_wake()?;
        Ok(Idle {
            woken,
            wait: self.editor.completion_retiring().then_some(FRAME_INTERVAL),
        })
    }

    /// Deliver the completion wake the retiring provider is owed, if any.
    pub fn completion_wake(&mut self) -> io::Result<Option<HostOutputs>> {
        if !self.editor.completion_retiring() {
            return Ok(None);
        }
        let host = self
            .delivery
            .apply(&mut self.editor, Completion::CompletionWake.into())?;
        self.redraw = true;
        Ok(Some(host))
    }

    /// Most recent resize applied by a turn, for an offscreen viewport.
    pub(crate) fn take_resize(&mut self) -> Option<(u16, u16)> {
        self.resize.take()
    }

    /// Whether accepted work is still outstanding.
    pub fn pending(&self) -> bool {
        self.editor.async_pending()
    }

    fn frame_wait(&self, animated: bool, now: Instant) -> Option<Duration> {
        if self.redraw {
            Some(Duration::ZERO)
        } else if animated || self.painted_animation {
            self.animation_due
                .map(|due| due.saturating_duration_since(now))
        } else {
            None
        }
    }

    /// How long until the session next needs a turn or a frame: `None`
    /// sleeps until an event arrives.
    pub(crate) fn next_wake(&self, now: Instant) -> Option<Duration> {
        self.frame_wait(animated(&self.editor), now)
            .or_else(|| self.editor.completion_retiring().then_some(FRAME_INTERVAL))
    }

    /// Whether a frame is due now.
    pub fn frame_due(&self, now: Instant) -> Option<FrameDue> {
        let animated = animated(&self.editor);
        (self.frame_wait(animated, now) == Some(Duration::ZERO)).then_some(FrameDue { animated })
    }

    /// The frame was shown.
    pub fn painted(&mut self, frame: FrameDue, now: Instant) {
        self.redraw = false;
        self.painted_animation = frame.animated;
        self.animation_due = Some(now + FRAME_INTERVAL);
    }

    /// The frame step on a surface the presentation owns: record the tape's
    /// `Frame` action, prepare, paint, check the cells. Returns where the
    /// caret goes; a tape failure is the error of the step.
    pub fn draw(
        &mut self,
        frame: &mut ratatui::Frame,
        record: bool,
    ) -> io::Result<Option<(u16, u16)>> {
        crate::frame_capture::observe_frame_facts(
            &mut self.editor,
            &mut self.painter,
            frame,
            record,
            &mut self.facts,
        )
    }

    /// The last drawn frame's facts: whether text goes to a field, and the
    /// driven pane's document and revision.
    pub(crate) fn frame_facts(&self) -> crate::frame_capture::FrameFacts {
        self.facts
    }

    /// Record the end once, let every accepted write finish, cancel the rest,
    /// close the tape and return the first failure. Also the way out after a
    /// transport failure, so that an accepted save is not lost with the pipe.
    pub fn shutdown(self) -> io::Result<()> {
        self.shutdown_within(SETTLE_LIMIT)
    }

    /// [`Session::shutdown`] with its own limit on how long accepted work
    /// may take to settle.
    pub(crate) fn shutdown_within(self, limit: Duration) -> io::Result<()> {
        self.shutdown_with(limit, false)
    }

    /// Headless shutdown delivers the completion wake after both the analysis stop
    /// report and the completion worker's final cleanup, in either order (#863).
    pub(crate) fn shutdown_in_order(self, limit: Duration) -> io::Result<()> {
        self.shutdown_with(limit, true)
    }

    fn shutdown_with(mut self, limit: Duration, ordered: bool) -> io::Result<()> {
        self.editor.begin_shutdown()?;
        let deadline = Instant::now() + limit;
        let mut held = None;
        while self.editor.async_pending() || held.is_some() {
            if ordered {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "editor jobs did not settle",
                    ));
                }
                match ordered_shutdown_event(
                    &mut held,
                    self.editor.analysis_stopping(),
                    self.editor.completion_exit_pending(),
                    || {
                        self.app
                            .recv_timeout_with(remaining.min(QUIESCENCE_POLL), &self.clock)
                    },
                ) {
                    Ok(Some(event)) => {
                        Delivery::Recorded.apply(&mut self.editor, event)?;
                    }
                    Ok(None) => {}
                    Err(RecvTimeoutError::Timeout) => {
                        self.completion_wake()?;
                    }
                    Err(error) => return Err(io::Error::other(error)),
                }
                continue;
            }
            self.settle_step(deadline, Instant::now())?;
        }
        self.editor.tape().finish()?;
        if let Some(error) = self.editor.take_shutdown_error() {
            return Err(io::Error::other(error));
        }
        Ok(())
    }

    fn settle_step(&mut self, deadline: Instant, now: Instant) -> io::Result<()> {
        let remaining = deadline.saturating_duration_since(now);
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "editor jobs did not settle",
            ));
        }
        match self
            .app
            .recv_timeout_with(remaining.min(QUIESCENCE_POLL), &self.clock)
        {
            Ok(event) => Delivery::Recorded.apply(&mut self.editor, event).map(drop),
            Err(RecvTimeoutError::Timeout) => self.completion_wake().map(drop),
            Err(error) => Err(io::Error::other(error)),
        }
    }
}

/// Sample both gates before receiving: even if cleanup ends during a timeout,
/// the next step must deliver a held wake before polling for another one.
fn ordered_shutdown_event(
    held: &mut Option<Event>,
    analysis_stopping: bool,
    completion_exit_pending: bool,
    receive: impl FnOnce() -> Result<Event, RecvTimeoutError>,
) -> Result<Option<Event>, RecvTimeoutError> {
    if !analysis_stopping && !completion_exit_pending {
        return match held.take() {
            Some(wake) => Ok(Some(wake)),
            None => receive().map(Some),
        };
    }
    match receive() {
        Ok(wake @ Event::Completion(Completion::CompletionWake)) => {
            // As on the lane, a single hint covers the whole mailbox.
            *held = Some(wake);
            Ok(None)
        }
        Err(RecvTimeoutError::Timeout) => Ok(None),
        result => result.map(Some),
    }
}

/// Why [`Session::wait`] returned without an event.
#[derive(Debug)]
pub enum WaitError {
    Timeout,
    Disconnected,
    Failed(io::Error),
}

impl From<RecvTimeoutError> for WaitError {
    fn from(error: RecvTimeoutError) -> Self {
        match error {
            RecvTimeoutError::Timeout => Self::Timeout,
            RecvTimeoutError::Disconnected => Self::Disconnected,
        }
    }
}

fn animated(editor: &Editor) -> bool {
    editor.flash_range().is_some()
}

#[cfg(test)]
mod tests;
