//! The live prefix of Files and the complete source of Buffers. Native path
//! keys are only for joining the file inventory; actions use the document ID.
use crate::{Item, Payload, Picker};
use std::collections::HashMap;
use std::path::PathBuf;
use strop_core::id::DocumentId;

#[derive(Debug)]
pub struct OpenRow {
    pub line: usize,
    pub dirty: bool,
    pub last: bool,
    pub here: bool,
    pub detail: Option<String>,
    pub phase: Option<String>,
}

#[derive(Default)]
pub(super) struct Open {
    rows: HashMap<DocumentId, OpenRow>,
    inventory: HashMap<PathBuf, bool>,
    matched: usize,
    pub(super) after_close: Option<usize>,
}

impl Picker {
    pub fn open_row(&self, item: &Item) -> Option<&OpenRow> {
        let Payload::Buffer(id) = item.payload else {
            return None;
        };
        self.open.rows.get(&id)
    }

    /// Hold the logical row through a rebuilt catalog, including partial
    /// rankings where that row does not exist yet. User movement takes over.
    pub fn set_close_index(&mut self, index: Option<usize>) {
        self.open.after_close = index;
    }

    pub fn default_non_file(&self) -> bool {
        self.kind == crate::Kind::Files
            && self.inputs.search.text().is_empty()
            && !self.selection_moved
            && self.open.after_close.is_none()
            && self
                .current()
                .and_then(|item| self.open_row(item))
                .is_some_and(|row| row.detail.is_some())
    }

    pub fn extra_open(&self) -> usize {
        self.open.rows.len().saturating_sub(self.open.matched)
    }

    /// The native relative path is absent for non-files and outside files.
    pub fn set_open_rows(
        &mut self,
        rows: impl IntoIterator<Item = (Item, OpenRow, Option<PathBuf>)>,
    ) {
        debug_assert!(self.items.is_empty());
        self.open = Open::default();
        let mut items = Vec::new();
        for (item, row, path) in rows {
            let Payload::Buffer(id) = item.payload else {
                debug_assert!(false, "open row without a document");
                continue;
            };
            if let Some(path) = path {
                self.open.inventory.insert(path, false);
            }
            self.open.rows.insert(id, row);
            items.push(item);
        }
        self.append(items);
    }

    pub fn append_inventory(&mut self, mut items: Vec<Item>) {
        items.retain(|item| {
            let Payload::File(path) = &item.payload else {
                return true;
            };
            let Some(seen) = self.open.inventory.get_mut(path) else {
                return true;
            };
            if !*seen {
                *seen = true;
                self.open.matched = self.open.matched.saturating_add(1);
            }
            false
        });
        self.append(items);
    }
}
