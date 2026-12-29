//! Pure filename-draft provenance and edit-intent types (`#501`, RFC D3 `World`).

use std::sync::Arc;
use strop_core::worker::WorkerId;
use strop_core::workspace::{Observation, ResourceLocation};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileReference {
    pub draft: WorkerId,
    pub entry: usize,
    /// The row text the listing projected for this entry.
    pub text: String,
    pub location: ResourceLocation,
    pub observation: Observation,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RegisterEntry {
    pub source: Arc<FileReference>,
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileRegister {
    pub rows: Vec<Option<RegisterEntry>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowChange<'a> {
    /// An existing entry, name unchanged.
    Unchanged(&'a FileReference),
    /// An existing entry under a new name.
    Renamed(&'a FileReference),
    /// A copy of a file, from this folder or another.
    Copy(&'a FileReference),
    /// A name typed fresh: created on write.
    New,
    /// A blank row: no effect.
    Blank,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stamp {
    pub id: WorkerId,
    pub intent: u64,
    pub root: ResourceLocation,
}

/// Exact counts of pending operations in a filename draft, computed from the
/// same row provenance and classification that `:w` compiles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PendingChanges {
    pub new: usize,
    pub rename: usize,
    pub copy: usize,
    pub remove: usize,
    /// Local folders trash removed entries; remote folders delete them.
    pub trash: bool,
}

impl PendingChanges {
    pub(crate) fn total(self) -> usize {
        self.new
            .saturating_add(self.rename)
            .saturating_add(self.copy)
            .saturating_add(self.remove)
    }
}

/// What a change meant, for the one reader that cannot recover it from the
/// journal: the filename draft. It travels with the batch and is read when
/// the draft reconciles from the journal, so every edit path (single,
/// multi-cursor, `:d`, puts) is reconciled the same way.
#[derive(Debug, Clone, Default)]
pub(crate) enum EditIntent {
    /// Nothing the journal does not already say.
    #[default]
    Plain,
    /// An operator or ex delete; `linewise` when its ranges are whole lines.
    Delete { linewise: bool },
    /// `cc` over several lines: the removed rows are several source entries
    /// and none of them continues as the fresh line.
    ChangeLines,
    /// A put of yanked file rows: at each `(offset, prefix)` of the batch,
    /// `prefix` bytes of the inserted text are a break the put grew, then
    /// `count` copies of the register's rows.
    Paste {
        spots: Vec<(usize, usize)>,
        register: Arc<FileRegister>,
        count: usize,
    },
}
