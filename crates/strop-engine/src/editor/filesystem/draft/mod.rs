//! Filename edits are ordinary buffer edits over immutable native source tokens.
//! Text supplies destinations only; provenance supplies every source authority.
mod compile;
mod editing;
mod geometry;
mod names;
mod registers;
#[cfg(test)]
mod tests;
use super::*;
use imbl::{OrdMap, Vector};
use std::sync::Arc;
use strop_core::workspace::{DirectorySnapshot, Observation};
pub(crate) const ROW_LIMIT: usize = strop_core::fs::batch::STEP_LIMIT;
const TEXT_LIMIT: usize = 1024 * 1024;
pub(crate) const OVER_LIMIT: &str = "more than 512 entries; :filter first to edit names";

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
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Origin {
    Original(usize),
    Copy(Arc<FileReference>),
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Row {
    id: u64,
    origin: Option<Origin>,
    bytes: usize,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Geometry {
    rows: Vector<Row>,
    error: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Phase {
    Editing,
    Applying(WorkerId),
    Reloading,
    Unconfirmed(WorkerId),
}
/// What one draft row will do when written; the renderer labels rows
/// with it and the compiler classifies rows with it, so the preview and
/// the batch cannot disagree.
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

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Draft {
    pub id: WorkerId,
    pub root: ResourceLocation,
    pub revision: BufferRevision,
    pub phase: Phase,
    pub intent_epoch: u64,
    base: Arc<[Arc<FileReference>]>,
    pub(crate) targets: HashMap<u64, ResourceLocation>,
    geometry: Geometry,
    snapshots: OrdMap<usize, Geometry>,
    next_row: u64,
    pub latest: Option<DirectorySnapshot>,
    #[serde(skip)]
    pending_notice: Option<crate::editor::feedback::Notice>,
}
impl Draft {
    pub(crate) fn new(
        id: WorkerId,
        source: &super::super::Directory,
    ) -> Result<(Self, ropey::Rope), String> {
        if source.visible.len() > ROW_LIMIT {
            return Err(OVER_LIMIT.into());
        }
        let mut text = String::new();
        let mut rows = Vector::new();
        let mut base = Vec::with_capacity(source.visible.len());
        for (index, visible) in source.visible.iter().enumerate() {
            let entry = source
                .entries
                .get(*visible)
                .ok_or("directory row identity is invalid")?;
            let name = super::super::Directory::row_text(entry);
            if text.len().saturating_add(name.len()).saturating_add(1) > TEXT_LIMIT {
                return Err("filename draft exceeds its 1 MiB projection bound".into());
            }
            rows.push_back(Row {
                id: index as u64,
                origin: Some(Origin::Original(index)),
                bytes: name.len(),
            });
            text.push_str(&name);
            text.push('\n');
            base.push(Arc::new(FileReference {
                draft: id,
                entry: index,
                text: name,
                location: source.location_of(entry),
                observation: entry.observation.clone(),
            }));
        }
        let next_row = rows.len() as u64 + 1;
        rows.push_back(Row {
            id: next_row - 1,
            origin: None,
            bytes: 0,
        });
        let geometry = Geometry { rows, error: None };
        let mut snapshots = OrdMap::new();
        snapshots.insert(0, geometry.clone());
        Ok((
            Self {
                id,
                root: source.location.clone(),
                revision: BufferRevision::new(0),
                phase: Phase::Editing,
                base: base.into(),
                geometry,
                snapshots,
                next_row,
                latest: None,
                intent_epoch: 0,
                targets: HashMap::new(),
                pending_notice: None,
            },
            ropey::Rope::from_str(&text),
        ))
    }
    pub(crate) fn source(&self, line: usize) -> Option<&FileReference> {
        if self.geometry.error.is_some() {
            return None;
        }
        match self.geometry.rows.get(line)?.origin.as_ref()? {
            Origin::Original(index) => self.base.get(*index).map(AsRef::as_ref),
            Origin::Copy(source) => Some(source.as_ref()),
        }
    }
    /// What row `line`, now reading `name`, does when written.
    pub(crate) fn row_change(&self, line: usize, name: &str) -> RowChange<'_> {
        if name.is_empty() {
            return RowChange::Blank;
        }
        let Some(row) = self.geometry.rows.get(line) else {
            return RowChange::New;
        };
        match &row.origin {
            None => RowChange::New,
            Some(Origin::Copy(source)) => RowChange::Copy(source),
            Some(Origin::Original(index)) => match self.base.get(*index) {
                Some(source)
                    if source.text == name
                        || self
                            .destination(name)
                            .is_ok_and(|(destination, _)| destination == source.location) =>
                {
                    RowChange::Unchanged(source)
                }
                Some(source) => RowChange::Renamed(source),
                None => RowChange::New,
            },
        }
    }
    /// The location a row's text names, and whether it names a folder.
    pub(super) fn destination(&self, name: &str) -> Result<(ResourceLocation, bool), String> {
        let decoded = names::decode(name)?;
        let directory = decoded.as_os_str().as_encoded_bytes().last() == Some(&b'/');
        let relative: std::path::PathBuf = decoded.components().collect();
        Ok((
            ResourceLocation {
                filesystem: self.root.filesystem.clone(),
                path: self.root.path.join(relative),
            },
            directory,
        ))
    }
    pub(crate) fn location(&self, line: usize) -> Option<ResourceLocation> {
        if self.phase == Phase::Reloading {
            if let Some(target) = self.row_id(line).and_then(|row| self.targets.get(&row)) {
                return Some(target.clone());
            }
        }
        self.source(line).map(|source| source.location.clone())
    }
    pub(crate) fn error(&self) -> Option<&str> {
        self.geometry.error.as_deref()
    }
    pub(crate) fn row_id(&self, line: usize) -> Option<u64> {
        self.geometry.rows.get(line).map(|row| row.id)
    }
    pub(crate) fn editable(&self) -> bool {
        self.phase == Phase::Editing
    }
    pub(crate) fn pending_notice(&self) -> Option<&crate::editor::feedback::Notice> {
        self.editable()
            .then_some(self.pending_notice.as_ref())
            .flatten()
    }
    pub(crate) fn pending_changes(&self, buffer: &strop_core::Buffer) -> PendingChanges {
        let trash = self.root.filesystem == strop_core::workspace::Filesystem::Local;
        if !self.editable() || self.geometry.error.is_some() {
            return PendingChanges {
                trash,
                ..Default::default()
            };
        }
        let mut counts = PendingChanges {
            trash,
            ..Default::default()
        };
        let mut represented = vec![false; self.base.len()];
        let lines = buffer.len_lines();
        for (line, row) in self.geometry.rows.iter().enumerate() {
            if let Some(Origin::Original(index)) = &row.origin {
                if let Some(slot) = represented.get_mut(*index) {
                    *slot = true;
                }
            }
            if line >= lines {
                continue;
            }
            let start = buffer.line_start(line);
            let end = buffer.line_end(line);
            if start == end {
                continue;
            }
            let slice = buffer.text().byte_slice(start..end);
            let name = slice
                .as_str()
                .map(std::borrow::Cow::Borrowed)
                .unwrap_or_else(|| std::borrow::Cow::Owned(slice.to_string()));
            match self.row_change(line, &name) {
                RowChange::New => counts.new = counts.new.saturating_add(1),
                RowChange::Renamed(_) => counts.rename = counts.rename.saturating_add(1),
                RowChange::Copy(_) => counts.copy = counts.copy.saturating_add(1),
                RowChange::Unchanged(_) | RowChange::Blank => {}
            }
        }
        for present in represented {
            if !present {
                counts.remove = counts.remove.saturating_add(1);
            }
        }
        counts
    }
    fn allocate_row(&mut self, origin: Option<Origin>, bytes: usize) -> Result<Row, String> {
        let id = self.next_row;
        self.next_row = id.checked_add(1).ok_or("filename row identity exhausted")?;
        Ok(Row { id, origin, bytes })
    }
    pub(crate) fn valid(&self) -> bool {
        self.root.path.is_absolute()
            && self.base.len() <= ROW_LIMIT
            && self.geometry.rows.len() <= ROW_LIMIT + 1
            && self.geometry.rows.iter().all(|row| {
                row.id < self.next_row
                    && match &row.origin {
                        Some(Origin::Original(index)) => *index < self.base.len(),
                        Some(Origin::Copy(source)) => {
                            source.location.filesystem == self.root.filesystem
                        }
                        None => true,
                    }
            })
    }
}
