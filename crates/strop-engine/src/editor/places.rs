//! The places a command goes back to: marks (`m`, `'`), the last visual range
//! (`gv`), the last insert position (`gi`), the `g;` and `g,` walk over the
//! change list, the `Space u` undo browser and the occurrence sessions. One
//! owner, so what holds a position of a document is found in one place
//! (#501, `docs/specs/state.md` `E-edit`).

use super::{cursor, selecting, undo, visual};
use std::collections::HashMap;
use strop_core::id::DocumentId;

#[derive(Default)]
pub(crate) struct Places {
    /// `Space u` browser state (editor/undo.rs); None when closed.
    pub(crate) undo_browser: Option<undo::UndoBrowser>,
    /// Live occurrence selection (0049 §7): needle + add-order ranges.
    /// Occurrence sessions and the selections an undo step began from.
    pub(crate) selecting: selecting::Selecting,
    /// Marks: char → (document, byte offset). `m{a}` sets, `'{a}` jumps.
    pub(crate) marks: HashMap<char, (DocumentId, usize)>,
    /// Last visual range for `gv` (recorded per visual-mode key).
    pub(crate) last_visual: Option<visual::LastVisual>,
    /// Where the last insert session was for `gi`.
    pub(crate) last_insert_pos: Option<(DocumentId, cursor::LinePos)>,
    /// g;/g, walk: (index, history depth it was taken at) — a new
    /// commit invalidates the walk.
    pub(crate) change_idx: Option<(usize, usize)>,
}
