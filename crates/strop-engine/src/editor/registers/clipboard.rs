//! The system clipboard (`+`/`*`): writes stage a frontend effect,
//! reads run on a worker and land on the drain — never a subprocess on
//! the input path (0001 §3).

use std::sync::Arc;
use strop_core::worker::Ticket;

use crate::world::registers::{
    ClipboardKey, ClipboardResult, ClipboardSource, PasteDestination, UnavailableClipboard,
};

/// The worker reads from the installed source; its reply still belongs to
/// the document and surface that requested it, even if focus has moved.
pub(crate) struct ClipboardReads {
    pub(super) source: Arc<dyn ClipboardSource>,
    pub(crate) tx: ClipboardTx,
    pub(crate) pending: Option<(PasteDestination, Ticket<ClipboardKey>)>,
    pub(crate) write: Option<String>,
    pub(crate) out: Option<String>,
}

/// The clipboard reads' way onto the scheduler's channel.
#[derive(Clone)]
pub(crate) struct ClipboardTx(crate::effect::EngineSender<crate::editor::events::EngineEvent>);
impl ClipboardTx {
    pub(crate) fn deliver(&self, result: ClipboardResult) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(
            &self.0,
            crate::editor::events::EngineEvent::Clipboard(result),
        )
    }
}

impl ClipboardReads {
    pub(crate) fn new(
        events: crate::effect::EngineSender<crate::editor::events::EngineEvent>,
    ) -> Self {
        Self {
            source: Arc::new(UnavailableClipboard),
            tx: ClipboardTx(events),
            pending: None,
            write: None,
            out: None,
        }
    }
}

#[cfg(test)]
mod tests;
