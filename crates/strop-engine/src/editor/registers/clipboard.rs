//! The system clipboard (`+`/`*`): writes stage a frontend effect,
//! reads run on a worker and land on the drain — never a subprocess on
//! the input path (0001 §3).

use std::sync::{mpsc, Arc};
use strop_core::worker::{FailureKind, Outcome, Ticket};

use super::{ClipboardKey, ClipboardResult, Register, RegisterShape};

/// Where register text lands — one delivery for every surface, so a
/// stored register and a late clipboard read paste identically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PasteDestination {
    /// Normal-mode `p`/`P` in the document.
    Put { before: bool, count: usize },
    /// Insert-mode `Ctrl-R {reg}`: literal text at every cursor.
    Insert,
    /// The open `: / ? |` line.
    Prompt,
    /// The open picker's focused field.
    Picker,
}

/// A register as one-line field text: a linewise register of a single
/// line pastes that line (its break is the register's shape, not
/// content). Text with inner breaks stays whole so the field refuses
/// it visibly instead of truncating.
pub(super) fn field_text(register: &Register) -> &str {
    if register.shape != RegisterShape::Linewise {
        return &register.text;
    }
    let line = register
        .text
        .strip_suffix('\n')
        .map_or(register.text.as_str(), |line| {
            line.strip_suffix('\r').unwrap_or(line)
        });
    if line.contains('\n') {
        &register.text
    } else {
        line
    }
}

/// Supplies the `+` and `*` registers. Called on a clipboard worker,
/// never on the input path or during replay.
pub trait ClipboardSource: Send + Sync {
    fn read(&self) -> Outcome<String>;
}

/// The source an editor starts with: no provider installed, so `+` and
/// `*` reads report "unavailable". The binary installs the real one
/// through `Editor::set_clipboard_source`; the engine spawns nothing.
struct UnavailableClipboard;

impl ClipboardSource for UnavailableClipboard {
    fn read(&self) -> Outcome<String> {
        Outcome::failed(FailureKind::Unavailable, "no clipboard provider installed")
    }
}

/// The worker reads from the installed source; its reply still belongs to
/// the document and surface that requested it, even if focus has moved.
pub(crate) struct ClipboardReads {
    pub(super) source: Arc<dyn ClipboardSource>,
    pub(crate) tx: mpsc::Sender<ClipboardResult>,
    pub(crate) rx: Option<mpsc::Receiver<ClipboardResult>>,
    pub(crate) pending: Option<(PasteDestination, Ticket<ClipboardKey>)>,
}

impl Default for ClipboardReads {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            source: Arc::new(UnavailableClipboard),
            tx,
            rx: Some(rx),
            pending: None,
        }
    }
}

#[cfg(test)]
mod tests;
