//! Command-line origin and context types (`#501`, RFC D3 `World`).

use strop_core::{id::BufferRevision, Range};

use crate::world::input::ParserState;
use crate::world::panes::Pane;

/// Where a line opened: the whole originating pane (document, complete
/// selections, viewport) and the buffer revision. Cancelling restores
/// this verbatim; running validates it first.
#[derive(Debug, Clone)]
pub(crate) struct Origin {
    pub pane_index: usize,
    pub pane: Pane,
    pub revision: BufferRevision,
}

/// What the line is for. The sigil is derivable; the context is not.
#[derive(Debug, Clone)]
pub(crate) enum Context {
    Ex(Origin),
    Search {
        origin: Origin,
        /// The typed entry state (counts/register/operator) that
        /// survived crossing into the line (`2d/foo` keeps 2 and d).
        state: ParserState,
        backward: bool,
    },
    Pipe {
        origin: Origin,
        range: Range,
        visual: bool,
    },
}
