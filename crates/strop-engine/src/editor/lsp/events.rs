//! Where a language server's events go. A server's client starts on a worker,
//! before the editor knows the server exists; its events (a failed launch can
//! be the first) wait here until the editor adopts the transport, then ride
//! the scheduler's channel like every other family's, in the order they came.

use std::sync::Arc;

use parking_lot::Mutex;
use strop_core::shutdown::ShutdownSender;
use strop_lsp::LspEvent;
use strop_lsp_io::EventSink;

use crate::editor::events::EngineEvent;
use crate::effect::EngineSender;

enum Gate {
    Held(Vec<LspEvent>),
    Open(EngineSender<EngineEvent>),
}

/// One server's sink: held until [`ServerEvents::release`], then the channel.
pub(crate) struct ServerEvents(Mutex<Gate>);

impl ServerEvents {
    pub(crate) fn held() -> Arc<Self> {
        Arc::new(Self(Mutex::new(Gate::Held(Vec::new()))))
    }

    /// Post what waited, in order, and every later event straight through.
    pub(crate) fn release(&self, channel: EngineSender<EngineEvent>) {
        let mut gate = self.0.lock();
        if let Gate::Held(held) = &mut *gate {
            for event in std::mem::take(held) {
                channel.deliver(EngineEvent::Lsp(event));
            }
        }
        *gate = Gate::Open(channel);
    }
}

impl EventSink for ServerEvents {
    fn post(&self, event: LspEvent) -> bool {
        match &mut *self.0.lock() {
            Gate::Held(held) => {
                held.push(event);
                true
            }
            Gate::Open(channel) => channel.deliver(EngineEvent::Lsp(event)),
        }
    }
}
