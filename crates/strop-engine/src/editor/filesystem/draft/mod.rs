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

pub(crate) use crate::world::draft::{
    EditIntent, FileReference, FileRegister, PendingChanges, RegisterEntry, RowChange, Stamp,
};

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
/// Each row's change status against the baseline listing.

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
