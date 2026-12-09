//! Frontend scheduling. The owner polls one applied event at a time so its
//! physical effects can be flushed before the next event (and count toward
//! the same turn budget). Rendering and parking belong to that owner.
use super::{events::*, trace::drive::Action, Editor};
use std::io;
use std::time::{Duration, Instant};

/// Everything the engine asks of its host after one step (#526). The
/// one-shot fields are set for the step that caused them and not repeated;
/// the state fields hold the current value on every step. A presentation
/// reads no other state of the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostOutputs {
    /// Copy this text to the system clipboard. Once.
    pub set_clipboard: Option<String>,
    /// Paint every cell, not only what changed. Once.
    pub repaint: bool,
    pub cursor_style: CursorStyle,
    /// Whether the host delivers mouse reports (`:set mouse`).
    pub mouse_capture: bool,
    /// The editor is done: stop the loop and shut down.
    pub quit: bool,
}

/// What one [`Turn::step`] returns: how the turn went, and what the engine
/// asks of the host because of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Stepped {
    pub step: Step,
    pub host: HostOutputs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorStyle {
    pub shape: CursorShape,
    pub blinking: bool,
}

pub const FRAME_INTERVAL: Duration = Duration::from_millis(16);

#[derive(Default, Clone, Copy)]
pub enum Delivery {
    #[default]
    Recorded,
    /// Benchmarks that isolate reducer cost, without after-event services.
    ReducerOnly,
}

impl Delivery {
    pub fn apply(self, editor: &mut Editor, event: impl Into<Event>) -> io::Result<HostOutputs> {
        let event = event.into();
        match self {
            Self::Recorded => {
                editor.recorded_action(Action::Event(event), editor.tape().sample_tick())?;
            }
            Self::ReducerOnly => editor.handle_app_event(event),
        }
        Ok(editor.host_outputs())
    }
}

pub struct Driver {
    app: EventReceiver,
    input: Option<EventReceiver>,
    redraw: bool,
    painted_animation: bool,
    animation_due: Option<Instant>,
    resize: Option<(u16, u16)>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Applied,
    Idle,
    Finished,
    InputClosed,
}

pub struct Turn<'a> {
    driver: &'a mut Driver,
    start: Instant,
    processed: usize,
    delivery: Delivery,
}

impl Turn<'_> {
    pub fn step(&mut self, editor: &mut Editor, now: Instant) -> io::Result<Stepped> {
        if self.processed >= EVENTS_PER_TURN
            || (self.processed != 0 && now.duration_since(self.start) >= TURN_BUDGET)
            || (self.driver.input.is_some() && editor.should_quit())
        {
            return Ok(stepped(editor, Step::Finished));
        }
        let event = match self.driver.input.as_ref().map(EventReceiver::try_recv) {
            Some(Ok(event)) => Some(event),
            Some(Err(TryRecvError::Disconnected)) => {
                editor.request_quit();
                return Ok(stepped(editor, Step::InputClosed));
            }
            _ => self.driver.app.try_recv().ok(),
        };
        let Some(event) = event else {
            let step = if self.processed == 0 {
                Step::Idle
            } else {
                Step::Finished
            };
            return Ok(stepped(editor, step));
        };
        if let Event::Request(Request::Resize { columns, rows }) = event {
            self.driver.resize = Some((columns, rows));
        }
        let host = self.delivery.apply(editor, event)?;
        if self.driver.input.is_some() {
            editor.trace_state();
        }
        self.processed += 1;
        self.driver.redraw = true;
        Ok(Stepped {
            step: Step::Applied,
            host,
        })
    }
}

fn stepped(editor: &mut Editor, step: Step) -> Stepped {
    Stepped {
        step,
        host: editor.host_outputs(),
    }
}

/// Captures the animation that prompted this frame *before* drawing: drawing
/// advances the logical tape clock and the animation may expire during it.
#[derive(Clone, Copy)]
pub struct FrameDue {
    animated: bool,
}

impl Driver {
    pub fn new(app: EventReceiver, input: Option<EventReceiver>) -> Self {
        Self {
            app,
            input,
            redraw: true,
            painted_animation: false,
            animation_due: None,
            resize: None,
        }
    }
    pub fn turn(&mut self, now: Instant, delivery: Delivery) -> Turn<'_> {
        Turn {
            driver: self,
            start: now,
            processed: 0,
            delivery,
        }
    }
    /// Most recent resize applied by the driver, for an offscreen viewport.
    pub fn take_resize(&mut self) -> Option<(u16, u16)> {
        self.resize.take()
    }
    pub fn wait_event(&self, wait: Duration) -> Result<Event, RecvTimeoutError> {
        self.app.recv_timeout(wait)
    }
    /// Deliver the completion wake the retiring provider is owed, if any.
    pub fn completion_wake(
        &mut self,
        editor: &mut Editor,
        delivery: Delivery,
    ) -> io::Result<Option<HostOutputs>> {
        if !editor.completion_retiring() {
            return Ok(None);
        }
        let host = delivery.apply(editor, Completion::CompletionWake)?;
        self.redraw = true;
        Ok(Some(host))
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
    pub fn next_wake(&self, editor: &Editor, now: Instant) -> Option<Duration> {
        self.frame_wait(animated(editor), now)
            .or_else(|| editor.completion_retiring().then_some(FRAME_INTERVAL))
    }
    pub fn frame_due(&self, editor: &Editor, now: Instant) -> Option<FrameDue> {
        let animated = animated(editor);
        (self.frame_wait(animated, now) == Some(Duration::ZERO)).then_some(FrameDue { animated })
    }
    pub fn painted(&mut self, frame: FrameDue, now: Instant) {
        self.redraw = false;
        self.painted_animation = frame.animated;
        self.animation_due = Some(now + FRAME_INTERVAL);
    }
    pub fn shutdown(mut self, editor: &mut Editor) -> io::Result<()> {
        editor.begin_shutdown()?;
        let deadline = Instant::now() + Duration::from_secs(30);
        while editor.async_pending() {
            self.settle_step(editor, deadline, Instant::now())?;
        }
        editor.tape().finish()?;
        if let Some(error) = editor.take_shutdown_error() {
            return Err(io::Error::other(error));
        }
        Ok(())
    }
    fn settle_step(
        &mut self,
        editor: &mut Editor,
        deadline: Instant,
        now: Instant,
    ) -> io::Result<()> {
        let remaining = deadline.saturating_duration_since(now);
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "editor jobs did not settle",
            ));
        }
        match self.wait_event(remaining.min(QUIESCENCE_POLL)) {
            Ok(event) => Delivery::Recorded.apply(editor, event).map(drop),
            Err(RecvTimeoutError::Timeout) => {
                self.completion_wake(editor, Delivery::Recorded).map(drop)
            }
            Err(error) => Err(io::Error::other(error)),
        }
    }
}

fn animated(editor: &Editor) -> bool {
    editor.flash_range().is_some() || editor.cursor_fade_progress().is_some()
}

#[cfg(test)]
mod tests;
