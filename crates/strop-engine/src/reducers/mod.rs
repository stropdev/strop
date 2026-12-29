//! Independent feature reducers (`#501`, RFC D3).
//!
//! Reducers sit strictly above `crate::world` and strictly below `crate::editor`:
//! they own feature state and pure feature transitions, never import `crate::editor`,
//! and never import sibling reducer modules. Cross-feature transitions are emitted
//! as typed [`Intent`]s on [`StepOut`] and drained by the top-level dispatcher in
//! bounded FIFO order.

pub(crate) mod collect;
pub(crate) mod completion;
pub(crate) mod editing;
pub(crate) mod files;
pub(crate) mod git;
pub(crate) mod lsp;
pub(crate) mod picker;
pub(crate) mod shell;

use std::collections::VecDeque;

use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::{CancelReason, WorkerId};

/// Bounded FIFO intent drain depth cap (RFC D3 acyclic reducer law).
pub(crate) const MAX_INTENT_DEPTH: usize = 4;

/// External work requested by a feature reducer for the scheduler to launch or cancel.
pub(crate) enum ReducerEffect {
    LaunchShell {
        ticket: crate::effect::Ticket,
        intent: shell::ShellIntent,
        input: Option<String>,
    },
    CancelTicket {
        request: WorkerId,
        reason: CancelReason,
    },
}

/// Cross-feature transitions emitted by one reducer and routed by the top-level dispatcher.
pub(crate) enum Intent {
    OpenUserPath {
        path: String,
        intent: files::io::OpenIntent,
    },
    OpenShellOutput {
        buffer: Box<strop_core::Buffer>,
        meta: shell::ShellOutputMeta,
        status: String,
        focus: bool,
    },
    ApplyShellEdit {
        document: DocumentId,
        revision: BufferRevision,
        edits: Vec<strop_core::Replacement>,
        land_at: usize,
        flash_cursor: bool,
        success_message: String,
        error_prefix: &'static str,
        reject_label: &'static str,
    },
    RefuseReadonly,
}

/// Pure output accumulator passed into every feature reducer step (RFC D3).
#[derive(Default)]
pub(crate) struct StepOut {
    pub(crate) effects: Vec<ReducerEffect>,
    pub(crate) intents: VecDeque<Intent>,
}

impl StepOut {
    pub(crate) fn effect(&mut self, effect: ReducerEffect) {
        self.effects.push(effect);
    }

    pub(crate) fn intent(&mut self, intent: Intent) {
        self.intents.push_back(intent);
    }
}
