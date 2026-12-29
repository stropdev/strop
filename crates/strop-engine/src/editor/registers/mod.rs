//! Registers and paste (vim's " machinery) plus the system clipboard
//! (`+` and `*`). Reads run on workers;
//! results land on the drain — never a subprocess on the input path.
//!
//! Register CONTENT is a typed domain (R13): [`Register`] carries its
//! text plus a [`RegisterShape`] — the `(String, bool)` tuple could
//! not say blockwise, and a block needs its rectangle width in
//! display cells to land straight under configured tabs and wide
//! clusters. No bare `bool` crosses the register or paste boundary.

mod clipboard;
mod put;
mod store;

use strop_core::id::DisplayColumn;
use strop_core::worker::{Completion, Outcome, Ticket};

use super::{trace, Editor};
use clipboard::field_text;
pub use clipboard::ClipboardSource;
pub(crate) use clipboard::{ClipboardReads, PasteDestination};
pub use store::RegisterError;
pub(crate) use store::{Origin, RegisterStore};

/// The document that asked for a clipboard read (R9): the terminal
/// result owns this ticket — a paste lands only in the buffer that
/// requested it, and failures surface instead of collapsing into
/// "empty clipboard".
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ClipboardKey {
    pub document: strop_core::id::DocumentId,
}

/// The owned terminal clipboard-read result.
pub type ClipboardResult = Completion<ClipboardKey, String>;

/// How register text sits in the document when it lands — vim's
/// three register shapes. Blockwise carries the rectangle's cell
/// width, measured with the configured tab size at yank time, so
/// paste replays the same rectangle on any tab/wide-char mix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterShape {
    Characterwise,
    Linewise,
    /// Rows joined by `\n` in [`Register::text`]; `width` is the
    /// rectangle's width in display cells.
    Blockwise {
        width: DisplayColumn,
    },
}

/// One register cell: text + shape (vim's unnamed register is `"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    pub shape: RegisterShape,
    pub file_provenance: Option<std::sync::Arc<super::filesystem::draft::FileRegister>>,
    /// What each of several cursors yanked, in document order
    /// (many-selections RFC §4); empty for a yank from one. `text` is the
    /// pieces joined by newlines.
    pub pieces: Vec<String>,
}

impl Register {
    pub(crate) fn characterwise(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            shape: RegisterShape::Characterwise,
            file_provenance: None,
            pieces: Vec::new(),
        }
    }

    /// Whole lines. The text ends in a line break, as Vim's does: lines
    /// taken through a last line without one gain it here, and a put
    /// below such a line drops it again (`put.rs`).
    pub(crate) fn linewise(text: impl Into<String>) -> Self {
        let mut text = text.into();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        Self {
            text,
            shape: RegisterShape::Linewise,
            file_provenance: None,
            pieces: Vec::new(),
        }
    }

    /// `width` is the rectangle's width in display cells (the same
    /// streamed layout that measured it at yank).
    pub(crate) fn blockwise(text: impl Into<String>, width: DisplayColumn) -> Self {
        Self {
            text: text.into(),
            shape: RegisterShape::Blockwise { width },
            file_provenance: None,
            pieces: Vec::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The register as several cursors yanked it: one piece each, in
    /// document order (many-selections RFC §4).
    pub(crate) fn with_pieces(mut self, pieces: Vec<String>) -> Self {
        if pieces.len() > 1 {
            self.pieces = pieces;
        }
        self
    }
}

/// The largest plain yank mirrored to the system clipboard. OSC52 is
/// base64 through the terminal; terminals cap or stall well below this.
const CLIPBOARD_MIRROR_MAX: usize = 1 << 20;

/// What one register read yields — THE read path (plan 0092 §1):
/// `p`/`P`, insert `Ctrl-R`, and every prompt and picker field ask
/// here, so a name means the same text on every surface.
pub(crate) enum RegisterRead {
    Text(Register),
    /// `"+`/`"*`: the live system clipboard is a provider job; the
    /// caller names where the text lands when it arrives.
    Clipboard,
}

impl Editor {
    /// `Ctrl-R "` in a picker uses the same single-line text as delivery,
    /// without cloning the register just to decide whether to offer it.
    pub(crate) fn can_paste_picker_yank(&self) -> bool {
        self.repeat.registers.get(None).is_ok_and(|register| {
            let text = field_text(register);
            !text.is_empty() && !text.contains(['\r', '\n'])
        })
    }

    /// The register's current content. Total: an invalid name reads
    /// empty, and `+`/`*` read what this editor last wrote there (the
    /// live clipboard is asynchronous — see [`RegisterRead`]).
    pub fn register(&self, name: Option<char>) -> Register {
        match self.read_register(name) {
            Ok(RegisterRead::Text(register)) => register,
            Ok(RegisterRead::Clipboard) => self
                .repeat
                .registers
                .get(Some('+'))
                .cloned()
                .unwrap_or_else(|_| Register::characterwise("")),
            Err(_) => Register::characterwise(""),
        }
    }

    pub(crate) fn read_register(&self, name: Option<char>) -> Result<RegisterRead, RegisterError> {
        let computed = |text: Option<String>| {
            Ok(RegisterRead::Text(Register::characterwise(
                text.unwrap_or_default(),
            )))
        };
        match name {
            Some('+' | '*') => Ok(RegisterRead::Clipboard),
            // vim's read-only registers are views of editor state
            Some('.') => computed(self.repeat.dot.insert.clone()),
            Some(':') => computed(self.cmdline.last_command_line().map(str::to_owned)),
            Some('/') => computed(
                self.repeat
                    .last_search
                    .as_ref()
                    .map(|search| search.query.source().to_owned()),
            ),
            Some('%') => computed(
                self.buf()
                    .path
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
            ),
            // the alternate file: the buffer `Ctrl-^` would go to
            Some('#') => computed(
                self.mru
                    .iter()
                    .filter(|id| **id != self.current())
                    .find_map(|id| self.docs.get(*id))
                    .and_then(|doc| doc.buf().path.as_ref())
                    .map(|path| path.to_string_lossy().into_owned()),
            ),
            name => self
                .repeat
                .registers
                .get(name)
                .map(|register| RegisterRead::Text(register.clone())),
        }
    }

    /// A register name an operator may write (`"_` included). Refusing
    /// before the edit keeps a `".dd` from deleting text it cannot keep.
    pub(crate) fn register_writable(&mut self, name: Option<char>) -> bool {
        match RegisterStore::writable(name) {
            Ok(()) => true,
            Err(error) => {
                self.message = error.to_string();
                false
            }
        }
    }

    /// `y`: the text lands in `name` (the unnamed yank fills `"0`).
    pub(crate) fn yank_register(&mut self, name: Option<char>, register: Register) {
        self.write_register(name, register, Origin::Yank);
    }

    /// `d`/`c`/`x`: the numbered shift and the small-delete register
    /// apply. `reg_one` is vim's `use_reg_one` (see [`reg_one_motion`]).
    pub(crate) fn delete_register(
        &mut self,
        name: Option<char>,
        register: Register,
        reg_one: bool,
    ) {
        self.write_register(name, register, Origin::Delete { reg_one });
    }

    fn write_register(&mut self, name: Option<char>, register: Register, origin: Origin) {
        match self.repeat.registers.write(name, register, origin) {
            // A plain yank is a copy (0092 §1.4), but only an explicit
            // `"+y` may push megabytes through the terminal.
            Ok(Some(clipboard))
                if !matches!(name, Some('+' | '*')) && clipboard.len() > CLIPBOARD_MIRROR_MAX =>
            {
                self.message = format!(
                    "yanked {} bytes — too large to copy to the system clipboard (\"+y forces it)",
                    clipboard.len()
                );
            }
            // Stage the write for the recorded frontend-effect boundary.
            Ok(Some(clipboard)) => self.clipboard_write = Some(clipboard),
            Ok(None) => {}
            Err(error) => self.message = error.to_string(),
        }
        // the register is no longer the recording: `@a` replays what
        // `"a` now holds (vim executes register content)
        if let Some(name) = name.filter(char::is_ascii_alphabetic) {
            self.repeat.macros.remove(&name.to_ascii_lowercase());
        }
    }

    /// A picker or prompt field yanked or removed text: it goes to the
    /// register file by the rules a document's does (0095 §2.5).
    pub(crate) fn store_field_write(&mut self, write: crate::editor::field::FieldWrite) {
        if !self.register_writable(write.register) {
            return;
        }
        let text = Register::characterwise(write.text);
        if write.yank {
            self.yank_register(write.register, text);
        } else {
            self.delete_register(write.register, text, false);
        }
    }

    /// `p`/`P` (vim `2p`): the register lands per its shape —
    /// charwise/linewise text repeats, a block repeats its rectangle
    /// horizontally; always one undo unit.
    pub(crate) fn paste(&mut self, name: Option<char>, count: usize, before: bool) {
        if self.buf().readonly {
            self.message = "readonly buffer".into();
            return;
        }
        self.paste_from(name, PasteDestination::Put { before, count });
    }

    /// THE register read (plan 0092 §1): resolve `name`, then deliver.
    /// `+`/`*` resolve on a provider job and deliver on its result.
    pub(crate) fn paste_from(&mut self, name: Option<char>, destination: PasteDestination) {
        match self.read_register(name) {
            Ok(RegisterRead::Text(register)) => self.deliver_paste(destination, register),
            Ok(RegisterRead::Clipboard) => self.clipboard_read(destination),
            Err(error) => self.message = error.to_string(),
        }
    }

    fn deliver_paste(&mut self, destination: PasteDestination, register: Register) {
        if register.is_empty() {
            return;
        }
        match destination {
            PasteDestination::Put { before, count } => {
                self.paste_register(&register, count, before)
            }
            PasteDestination::Insert => self.insert_literal(
                &register.text,
                crate::editor::insert::replay::InsertTargets::All,
            ),
            PasteDestination::Prompt => self.cmdline_paste(field_text(&register)),
            PasteDestination::Picker => self.paste_picker(field_text(&register)),
        }
    }

    /// The destination a read was requested for still has focus.
    fn paste_destination_live(&self, destination: PasteDestination) -> bool {
        match destination {
            PasteDestination::Put { .. } => true,
            PasteDestination::Insert => self.mode == crate::editor::Mode::Insert,
            PasteDestination::Prompt => self.cmdline.is_open(),
            PasteDestination::Picker => self.picker_open(),
        }
    }

    /// Install the provider for future `+` and `*` reads. An in-flight
    /// paste retains the source it started with.
    pub fn set_clipboard_source(&mut self, source: Box<dyn ClipboardSource>) {
        self.clipboard.source = source.into();
    }

    /// `Space p` / `"+p` / `Ctrl-R +`: spawn a clipboard read; the
    /// result lands in `handle_clipboard` on a later tick.
    pub(crate) fn clipboard_read(&mut self, destination: PasteDestination) {
        if self.clipboard.pending.is_some() {
            return; // one read in flight
        }
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.message = error.message;
                return;
            }
        };
        let request = issued.id;
        let ticket = Ticket {
            request,
            key: ClipboardKey {
                document: self.current(),
            },
        };
        self.clipboard.pending = Some((destination, ticket.clone()));
        self.trace_record(strop_core::trace::EventKind::JobStarted, || {
            serde_json::json!({"service":"clipboard","request":request.get(),
                "document":{"slot":self.current().index(),"generation":self.current().generation()}})
        });
        let source = self.clipboard.source.clone();
        let tx = self.clipboard.tx.clone();
        let key = ticket.key.clone();
        let job =
            crate::effect::EngineJob::spawning("clipboard.read", &key, move |runtime, failure| {
                if let Some(failure) = failure {
                    tx.deliver(Completion {
                        ticket,
                        outcome: Outcome::failed(failure.kind, failure.message),
                    });
                    return None;
                }
                Some(strop_core::worker::spawn_with(
                    runtime,
                    "strop-clipboard",
                    move |outcome| {
                        tx.deliver(Completion { ticket, outcome });
                    },
                    move |_| source.read(),
                ))
            });
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.tape);
    }

    /// One owned clipboard-read result.
    pub(crate) fn handle_clipboard(&mut self, result: ClipboardResult) {
        trace::services::clipboard(&*self.scheduler.trace_sink, &result);
        if !self.end_engine_ticket(result.ticket.request, &result.outcome) {
            return;
        }
        let Some((destination, ticket)) = self.clipboard.pending.as_ref() else {
            return;
        };
        if *ticket != result.ticket {
            trace::services::rejected(
                &*self.scheduler.trace_sink,
                "clipboard",
                "clipboard request superseded",
            );
            return;
        }
        let destination = *destination;
        self.clipboard.pending = None;
        // the read answers the document and surface that asked (0023
        // §4): a switch mid-read must not paste into the newly active
        // buffer, nor a closed prompt's text into the document
        if self.docs.is_empty()
            || self.current() != result.ticket.key.document
            || !self.paste_destination_live(destination)
        {
            self.message = "clipboard: destination changed — paste dropped".into();
            trace::services::rejected(&*self.scheduler.trace_sink, "clipboard", &self.message);
            return;
        }
        match result.outcome {
            // a trailing newline is vim's linewise paste convention;
            // Success("") is a real empty clipboard, not a failure
            Outcome::Success(text) if !text.is_empty() => {
                let register = if text.ends_with('\n') {
                    Register::linewise(text)
                } else {
                    Register::characterwise(text)
                };
                self.deliver_paste(destination, register);
            }
            Outcome::Success(_) => self.message = "clipboard: empty".into(),
            Outcome::Failed { failure, .. } => {
                self.message = format!("clipboard: {}", failure.message)
            }
            // the owning paste left (cancelled/superseded): nothing to do
            Outcome::Cancelled(_) => {}
        }
    }

    /// Bracketed paste (0017): one undo unit, no key interpretation —
    /// the payload is text, not keystrokes. A live prompt consumes it
    /// through the pending reducer; an open picker pastes into its
    /// focused field; in normal mode it behaves like p; a trailing
    /// newline pastes linewise (vim's paste plugin convention).
    pub fn paste_bracketed(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.cmdline.is_open() {
            self.cmdline_paste(text);
            return;
        }
        if self.picker_open() {
            self.paste_picker(text);
            return;
        }
        if self.mode == super::Mode::Insert {
            self.insert_literal(text, super::insert::replay::InsertTargets::Primary);
        } else {
            let register = if text.ends_with('\n') {
                Register::linewise(text)
            } else {
                Register::characterwise(text)
            };
            self.paste_register(&register, 1, false);
        }
    }
}

/// vim's `use_reg_one`: a delete over one of these motions always
/// fills `"1`, even within a line (`:help quote_number`).
pub(crate) fn reg_one_motion(target: &strop_grammar::Target) -> bool {
    use strop_grammar::Motion;
    matches!(
        target,
        strop_grammar::Target::Motion(
            Motion::MatchPair
                | Motion::Search(_)
                | Motion::SearchBackward(_)
                | Motion::ParagraphForward
                | Motion::ParagraphBackward
                | Motion::SentenceForward
                | Motion::SentenceBackward
                | Motion::Mark { exact: true, .. }
        )
    )
}
