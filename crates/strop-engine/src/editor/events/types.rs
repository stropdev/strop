//! The two kinds of thing that reach the reducer. A presentation sends a
//! [`Request`]; a worker, a timer or a watcher delivers a [`Completion`].
//! They travel on one lane as an [`Event`], and the type system keeps them
//! apart: a presentation holds a `RequestSender`, which cannot carry a
//! completion (SESS-2).
use serde::{Deserialize, Serialize};
use strop_core::frontend_input::{Input, Key};

use crate::editor::ShellResult;

/// What a presentation may send.
#[tauten::persisted]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    /// A key, text, a paste or the mouse. Physical facts are kept until the
    /// engine has selected the owner of the input.
    Input(Input),
    /// The terminal resized: a redraw is owed even with no input (0020 §12).
    Resize {
        columns: u16,
        rows: u16,
    },
    Focus(bool),
    /// A fact the presentation could not publish, as a closed list: it
    /// never puts text of its own on the message line (SESS-11).
    Notice(Notice),
    /// The window was closed, or the process was told to end.
    Quit,
    /// A request to quit as `:qa` would: refused, with a message, while a buffer is
    /// modified or a terminal runs. A session server's `Close` and `session stop` (#405).
    Close,
    /// A file the user dropped on the window, to open as `:e FILE` does (#409): refused while
    /// the current buffer is modified. Never typed anywhere. The path must be absolute.
    Open {
        path: String,
    },
}

/// What a presentation can tell the user through the editor.
#[tauten::persisted]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Notice {
    /// The copy did not fit the bridge's message limit; the register kept it.
    ClipboardCopyTooLarge,
    ClipboardUnavailable,
}

impl Notice {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::ClipboardCopyTooLarge => {
                "clipboard copy is too large for the bridge; register kept"
            }
            Self::ClipboardUnavailable => "clipboard unavailable; register kept",
        }
    }
}

impl Request {
    /// A key the way a frontend reports it.
    pub fn key(key: Key) -> Self {
        Self::Input(Input::Key(key.event()))
    }

    /// Input the editor ignores once it is finishing.
    pub(super) fn needs_live_view(&self) -> bool {
        matches!(
            self,
            Self::Input(_) | Self::Focus(_) | Self::Resize { .. } | Self::Close | Self::Open { .. }
        )
    }
}

/// Everything a worker, a timer or a watcher delivers. Only the engine
/// (and, after #479, the server) constructs one.
#[tauten::persisted]
#[derive(Serialize, Deserialize)]
pub enum Completion {
    TerminalUpdate(strop_terminal::model::SessionId),
    Terminal(Box<crate::editor::terminal::TerminalDone>),
    Lsp(strop_lsp::LspEvent),
    LspAttach(Box<crate::editor::lsp::attach::AttachRecord>),
    Shell(ShellResult),
    Io(crate::editor::io::IoEvent),
    RemoteCompletion(Box<crate::editor::ex::complete::paths::RemoteCompletionEvent>),
    Git(Box<crate::editor::GitJob>),
    /// A search source's stream: chunks, then one `Finished` that ends the ticket.
    Stream(crate::editor::picker::PickerEvent),
    PickerRanking(crate::editor::picker::ranking::Event),
    Analysis(crate::editor::analysis::AnalysisEvent),
    Resolution(crate::editor::resolution::ResolutionEvent),
    ResumeInput,
    /// A scheduler job's one outcome.
    Ended(crate::effect::Ended),
    /// Filesystem notifications landed on the bounded notify queue
    /// (0058 S7): a pure wake hint — the records ARE the state, so
    /// coalescing is legal (AR06).
    Notify,
    /// Completion owns bounded provider-state slots; this event only wakes a
    /// tape-recorded drain of those slots, so duplicate wakes may coalesce.
    CompletionWake,
    Clipboard(crate::editor::ClipboardResult),
    Recovery(Box<crate::editor::recovery::RecoveryDone>),
    Review(
        Box<
            strop_core::worker::Completion<
                crate::editor::changes::review::prepare::PreparationKey,
                crate::editor::changes::review::prepare::PreparedReview,
            >,
        >,
    ),
    /// `strop -`: one read of stdin, or `None` at its end.
    Stdin(Option<String>),
}

impl Completion {
    /// Deliveries that start no work once the view is finishing.
    pub(super) fn needs_live_view(&self) -> bool {
        matches!(self, Self::ResumeInput | Self::Stdin(_) | Self::Notify)
    }
}

/// One entry of the lane, and one entry of the tape.
#[tauten::persisted]
#[derive(Serialize, Deserialize)]
pub enum Event {
    Request(Request),
    Completion(Completion),
}

impl From<Request> for Event {
    fn from(request: Request) -> Self {
        Self::Request(request)
    }
}

/// What the engine's own families post on the scheduler's channel.
pub(crate) enum EngineEvent {
    Analysis(crate::editor::analysis::AnalysisEvent),
    Resolution(crate::editor::resolution::ResolutionEvent),
    Clipboard(crate::editor::ClipboardResult),
    RemoteCompletion(Box<crate::editor::ex::complete::paths::RemoteCompletionEvent>),
    Git(Box<crate::editor::GitJob>),
    Recovery(Box<crate::editor::recovery::RecoveryDone>),
    Io(Box<crate::editor::io::IoEvent>),
    Shell(Box<ShellResult>),
    Terminal(strop_terminal::model::SessionId),
    TerminalJob(Box<crate::editor::terminal::TerminalDone>),
    LspAttach(Box<crate::editor::lsp::attach::AttachRecord>),
    /// A language server's own event, posted by its client.
    Lsp(strop_lsp::LspEvent),
    Review(
        Box<
            strop_core::worker::Completion<
                crate::editor::changes::review::prepare::PreparationKey,
                crate::editor::changes::review::prepare::PreparedReview,
            >,
        >,
    ),
}

/// Family tests for the test-support receive helpers.
#[cfg(any(test, feature = "test-support"))]
impl EngineEvent {
    pub(crate) fn is_analysis(&self) -> bool {
        matches!(self, Self::Analysis(_))
    }

    pub(crate) fn is_resolution(&self) -> bool {
        matches!(self, Self::Resolution(_))
    }

    pub(crate) fn is_clipboard(&self) -> bool {
        matches!(self, Self::Clipboard(_))
    }

    pub(crate) fn is_remote_completion(&self) -> bool {
        matches!(self, Self::RemoteCompletion(_))
    }

    pub(crate) fn is_git(&self) -> bool {
        matches!(self, Self::Git(_))
    }

    pub(crate) fn is_recovery(&self) -> bool {
        matches!(self, Self::Recovery(_))
    }

    pub(crate) fn is_io(&self) -> bool {
        matches!(self, Self::Io(_))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn is_terminal(&self) -> bool {
        matches!(self, Self::Terminal(_) | Self::TerminalJob(_))
    }

    #[cfg(test)]
    pub(crate) fn is_shell(&self) -> bool {
        matches!(self, Self::Shell(_))
    }

    pub(crate) fn is_lsp_attach(&self) -> bool {
        matches!(self, Self::LspAttach(_) | Self::Lsp(_))
    }

    pub(crate) fn is_review(&self) -> bool {
        matches!(self, Self::Review(_))
    }
}

/// The scheduler's delivery, with the engine's families filled in.
pub(crate) type Delivery = crate::effect::Delivery<EngineEvent>;

impl From<Delivery> for Completion {
    fn from(delivery: Delivery) -> Self {
        match delivery {
            crate::effect::Delivery::Engine(EngineEvent::Analysis(event)) => Self::Analysis(event),
            crate::effect::Delivery::Engine(EngineEvent::Resolution(event)) => {
                Self::Resolution(event)
            }
            crate::effect::Delivery::Engine(EngineEvent::Clipboard(result)) => {
                Self::Clipboard(result)
            }
            crate::effect::Delivery::Engine(EngineEvent::RemoteCompletion(event)) => {
                Self::RemoteCompletion(event)
            }
            crate::effect::Delivery::Engine(EngineEvent::Git(job)) => Self::Git(job),
            crate::effect::Delivery::Engine(EngineEvent::Recovery(done)) => Self::Recovery(done),
            crate::effect::Delivery::Engine(EngineEvent::Io(event)) => Self::Io(*event),
            crate::effect::Delivery::Engine(EngineEvent::Shell(result)) => Self::Shell(*result),
            crate::effect::Delivery::Engine(EngineEvent::Terminal(session)) => {
                Self::TerminalUpdate(session)
            }
            crate::effect::Delivery::Engine(EngineEvent::TerminalJob(done)) => Self::Terminal(done),
            crate::effect::Delivery::Engine(EngineEvent::LspAttach(record)) => {
                Self::LspAttach(record)
            }
            crate::effect::Delivery::Engine(EngineEvent::Lsp(event)) => Self::Lsp(event),
            crate::effect::Delivery::Engine(EngineEvent::Review(done)) => Self::Review(done),
            crate::effect::Delivery::Ended(ended) => Self::Ended(ended),
            crate::effect::Delivery::Stream(event) => Self::Stream(event),
            crate::effect::Delivery::Rank(event) => Self::PickerRanking(event),
        }
    }
}

impl From<Completion> for Event {
    fn from(completion: Completion) -> Self {
        Self::Completion(completion)
    }
}
