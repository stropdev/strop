//! Where a client's events go. The io crate defines the sink; the owner of the
//! connection decides what a posted event becomes (the editor's scheduler
//! channel, a test's receiver), so the crate depends on neither.

use std::sync::Arc;

use strop_lsp::LspEvent;

/// A place for one client's events. A post fails only when the owner has gone
/// away, which is shutdown: the event has nobody to tell.
pub trait EventSink: Send + Sync + 'static {
    /// Whether the event was taken.
    fn post(&self, event: LspEvent) -> bool;
}

impl EventSink for std::sync::mpsc::Sender<LspEvent> {
    fn post(&self, event: LspEvent) -> bool {
        self.send(event).is_ok()
    }
}

/// A shared handle on an [`EventSink`], cloned into every task of a client.
#[derive(Clone)]
pub struct Events(Arc<dyn EventSink>);

impl Events {
    pub fn new(sink: impl EventSink) -> Self {
        Self(Arc::new(sink))
    }

    /// A handle on a sink its owner keeps hold of too.
    pub fn shared(sink: Arc<dyn EventSink>) -> Self {
        Self(sink)
    }
}

impl From<std::sync::mpsc::Sender<LspEvent>> for Events {
    fn from(tx: std::sync::mpsc::Sender<LspEvent>) -> Self {
        Self::new(tx)
    }
}

impl strop_core::shutdown::ShutdownSender<LspEvent> for Events {
    fn deliver(&self, event: LspEvent) -> bool {
        self.0.post(event)
    }
}
