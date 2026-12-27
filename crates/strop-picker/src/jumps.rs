//! Presentation of a jump, separate from its searchable label and subject.
use super::{Item, Kind, Picker};

#[derive(Debug)]
pub struct JumpRow {
    pub lead: String,
    pub name: String,
    pub folder: String,
    pub line: usize,
    pub excerpt: String,
}

impl Picker {
    pub fn jumps(rows: impl IntoIterator<Item = (Item, JumpRow)>) -> Self {
        let (items, jumps) = rows.into_iter().unzip();
        let mut picker = Self::new(Kind::Jumps, items, false);
        picker.jumps = jumps;
        picker
    }

    /// Use the catalog index (`Row::item`), not the current rank.
    pub fn jump_row(&self, item: usize) -> Option<&JumpRow> {
        self.jumps.get(item)
    }
}
