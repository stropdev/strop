//! The deterministic driver (R11): live drivers record one `Action` before
//! the reducer or render work runs; replay consumes those actions and
//! re-runs the SAME production handlers with native launches suppressed by
//! the tape. Service interleaving is the consumption order at the single
//! delivery boundary — never worker-completion wall time.
use std::io;

use serde::{Deserialize, Serialize};

use crate::editor::events::Event;
use crate::editor::Editor;
use strop_trace::replay::Tick;

#[tauten::persisted]
#[derive(Serialize, Deserialize)]
pub struct StartupOpen {
    pub target: crate::files::FileTarget,
    pub intent: super::super::io::OpenIntent,
}

/// Every external step a replay reproduces. `Event` carries the shared
/// typed `Event` (terminal input, paste, resize, GUI close, and every
/// completed worker/service result), so the live handler and the replayed
/// handler are one function.
#[tauten::persisted]
#[derive(Serialize, Deserialize)]
pub enum Action {
    /// The explicit start-services step after the seed, with an optional owned
    /// resource open. Local directories and remote resources share this path.
    Start {
        #[serde(default)]
        open: Option<StartupOpen>,
        /// Headless scripts omit the wall-clock-driven filesystem watch.
        watch: bool,
    },
    /// One external delivery, recorded at handler entry — before stale
    /// filters or acceptance decisions, so rejected results replay too.
    Event(Event),
    /// One rendered frame: the dimensions are inputs, the canonical cell
    /// observation is checked by the server's frame step.
    Frame { columns: u16, rows: u16 },
    /// Deliberate shutdown: session persistence is requested here and its
    /// terminal publication must land as an Event before the tape's `End`.
    Finish,
}

impl Editor {
    /// Quit and the end of the input stream can race an accepted write.
    /// Record the start of shutdown once; its completions follow on the tape.
    pub fn begin_shutdown(&mut self) -> io::Result<()> {
        if !self.finishing {
            self.recorded_action(Action::Finish, self.tape.sample_tick())?;
        }
        Ok(())
    }

    /// Live drivers: record the action, then run the shared body.
    pub fn recorded_action(&mut self, action: Action, tick: Tick) -> io::Result<()> {
        if self.tape_action_private(&action) {
            self.tape.omit_content("terminal")?;
            self.tape.action(tick, &action)?;
            return strop_trace_io::without_content(|| self.apply_recorded(action));
        }
        self.tape.action(tick, &action)?;
        self.apply_recorded(action)
    }

    /// The one body both modes execute. Native side effects are confined
    /// to the tape-gated call sites inside these handlers.
    pub(crate) fn apply_recorded(&mut self, action: Action) -> io::Result<()> {
        match action {
            Action::Start { open, watch } => {
                self.analysis.resolution.enabled = true;
                let startup_message = self.message.clone();
                self.recovery_read_prior();
                if let Some(open) = open {
                    self.lsp_start_services();
                    self.request_target(open.target, open.intent);
                } else {
                    self.discover_git();
                    self.lsp_start_services();
                }
                if watch {
                    self.start_notifications();
                }
                if !startup_message.is_empty() {
                    self.message = startup_message;
                }
            }
            Action::Event(event) => {
                self.handle_app_event(event);
                if self.view_is_live() {
                    self.lsp_sync_changed();
                    // Prefetch symbols, follow the breadcrumb and keep a shown
                    // collection loan.
                    crate::editor::symbols::warm(self);
                    crate::editor::symbols::follow(self);
                    crate::editor::collections::loans::take_shown(self);
                }
                if let Some(text) = self.clipboard_write.take() {
                    // The tape key is a recorded format name; old traces must still replay.
                    if self.tape.request("terminal.osc52", &text)? {
                        self.clipboard_out = Some(text);
                    }
                }
            }
            Action::Frame { .. } => {
                // A frame needs a painter, which the engine does not have:
                // the server's frame step records and checks it.
                return Err(io::Error::other(
                    "a frame is applied by the server's frame step",
                ));
            }
            Action::Finish => {
                self.finish_background_work();
            }
        }
        self.log_echo_message();
        self.tape.healthy()?;
        if !self.finishing {
            if let Some(error) = self.analysis.resolution.resume_error() {
                return Err(io::Error::other(error.to_owned()));
            }
        }
        if self.tape.observes() {
            self.tape.check(&self.witness())?;
        }
        Ok(())
    }

    /// The logical observation both modes must reproduce bit-for-bit.
    /// Document content is witnessed by digest — the startup seed carries
    /// the text itself; every per-action check proving equality does not
    /// need to ship it again.
    fn witness(&self) -> serde_json::Value {
        let documents: Vec<_> = self
            .docs
            .iter()
            .map(|(id, document)| {
                serde_json::json!({"document": id, "buffer": document.buf().witness()})
            })
            .collect();
        serde_json::json!({
            "documents": documents,
            "panes": self.panes,
            "mru": self.mru,
            "active": self.active_pane,
            "tabs": self.tabs,
            "mode": self.mode.chip(),
            "quit": self.should_quit,
            "message": self.message,
            "headless": crate::editor::state_json(self),
            "hover": self.hover_card(),
            "hunks": self.hunks(),
            "staged_hunks": self.staged_hunks(),
            "picker_items": self.picker.as_ref().map(|glue| &glue.picker.items),
        })
    }
}

/// What one replayed action was.
pub enum Replayed {
    /// The action ran through the shared body.
    Applied,
    /// A recorded frame. The server paints it, checks the recorded cells
    /// when `paint` is set, and calls [`Editor::frame_replayed`].
    Frame {
        columns: u16,
        rows: u16,
        paint: bool,
    },
}

impl Editor {
    /// The editor a recorded node stream starts from: the seed is taken
    /// first and the pure editor is reconstructed. Every recorded action is
    /// then consumed through [`Editor::replay_step`] until the deliberate
    /// `End`; any divergence, gap or unexpected residue is an error, never
    /// a warning.
    pub fn replaying(nodes: Vec<strop_trace::replay::Node>) -> io::Result<Editor> {
        let tape = std::rc::Rc::new(strop_trace::replay::Tape::replay(nodes));
        let seed: super::seed::Seed = tape.take_seed()?;
        seed.into_editor(tape)
    }

    /// Consume the next recorded action; `None` after the last one.
    pub fn replay_step(&mut self) -> io::Result<Option<Replayed>> {
        let Some(action) = self.tape.next::<Action>()? else {
            self.tape.healthy()?;
            return Ok(None);
        };
        if let Action::Frame { columns, rows } = action {
            if u32::from(columns) * u32::from(rows) > 1_000_000 {
                return Err(io::Error::other("invalid frame dimensions"));
            }
            return Ok(Some(Replayed::Frame {
                columns,
                rows,
                paint: !self.should_quit && !self.docs.is_empty(),
            }));
        }
        self.apply_recorded(action)?;
        Ok(Some(Replayed::Applied))
    }

    /// The rest of a replayed frame, after the server painted and checked it.
    pub fn frame_replayed(&mut self) -> io::Result<()> {
        self.log_echo_message();
        self.tape.healthy()
    }
}
