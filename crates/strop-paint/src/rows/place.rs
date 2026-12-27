//! The file fields of a place row (#1039). Keep the walk's paths and match
//! offsets intact: split only the visible labels, never the native target.
use crate::clip::width;
use strop_picker::{rank::OpenFile, Picker};

const GAP: usize = 2;
const NAME_SAMPLE: usize = 256;
const NAME_CAP: usize = 30;

#[derive(Debug)]
pub struct PlaceRow<'a> {
    pub name: &'a str,
    /// Includes the final slash, so its scalar count is the name offset.
    pub folder: &'a str,
    pub marks: &'static str,
}

impl<'a> PlaceRow<'a> {
    pub fn file(text: &'a str, open: Option<OpenFile>) -> Self {
        let (folder, name) = text
            .rfind('/')
            .and_then(|i| text.split_at_checked(i.saturating_add(1)))
            .unwrap_or(("", text));
        let marks = match open {
            None => "",
            Some(OpenFile {
                last: true,
                dirty: true,
            }) => "open · last ●",
            Some(OpenFile {
                last: true,
                dirty: false,
            }) => "open · last",
            Some(OpenFile {
                last: false,
                dirty: true,
            }) => "open ●",
            Some(OpenFile {
                last: false,
                dirty: false,
            }) => "open",
        };
        Self {
            name,
            folder,
            marks,
        }
    }

    /// Return the folder budget and the right-aligned mark, in the cells
    /// after the row marker. A long name borrows the entire folder slot.
    pub fn fit(&self, name_column: usize, cells: usize) -> (usize, &'static str) {
        let name = width(self.name);
        let mark = width(self.marks).saturating_add(GAP);
        let (available, marks) = if !self.marks.is_empty() && name.saturating_add(mark) <= cells {
            (cells.saturating_sub(mark), self.marks)
        } else {
            (cells, "")
        };
        let folder = if name.saturating_add(GAP) <= name_column {
            available.saturating_sub(name_column)
        } else {
            0
        };
        (folder, marks)
    }
}

/// Measure a bounded prefix, not the viewport: scrolling cannot move the
/// column, and a frame never walks a whole project to find the widest name.
pub fn file_name_column(picker: &Picker) -> usize {
    picker
        .rows
        .iter()
        .take(NAME_SAMPLE)
        .filter_map(|row| picker.items.get(row.item))
        .map(|item| width(PlaceRow::file(&item.text, None).name))
        .max()
        .unwrap_or(0)
        .saturating_add(GAP)
        .min(NAME_CAP)
}
