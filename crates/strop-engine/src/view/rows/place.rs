//! Files, Buffers and Jumps measure places in cells. Split only the visible path,
//! never the native target. A terminal or draft matches its name alone.
use crate::view::clip::width;
use strop_picker::{Kind, OpenRow, Picker};

const GAP: usize = 2;
const NAME_SAMPLE: usize = 256;
/// The line ends at column 68 on both the 80- and 100-cell layouts.
const LINE_END: usize = 68;

#[derive(Debug)]
pub struct PlaceRow<'a> {
    /// The portable match path, or a bare name when detail is present.
    pub text: &'a str,
    pub detail: Option<&'a str>,
    line: String,
    git_mark: Option<char>,
    marks: String,
    dirty: bool,
    mark_slot: usize,
}

/// Right edges are exclusive, measured from the start of the row.
#[derive(Debug)]
pub struct PlaceColumns {
    pub folder_room: usize,
    pub line: Option<(usize, String)>,
    pub git_mark: Option<(usize, char)>,
    pub marks: Option<(usize, String)>,
    pub dirty: Option<usize>,
}

impl<'a> PlaceRow<'a> {
    pub fn new(text: &'a str, open: Option<&'a OpenRow>, kind: Kind, empty_query: bool) -> Self {
        let detail = open.and_then(|row| row.detail.as_deref());
        let mut marks = String::new();
        let mut line = String::new();
        let mut dirty = false;
        if let Some(row) = open {
            if row.phase.is_none() {
                line = format!(":{}", row.line);
            }
            if kind == Kind::Files {
                marks.push_str(if row.last && empty_query {
                    "open · last"
                } else {
                    "open"
                });
            } else {
                if let Some(phase) = &row.phase {
                    marks.push_str(phase);
                }
                if row.here || row.last {
                    if !marks.is_empty() {
                        marks.push_str(" · ");
                    }
                    marks.push_str(if row.here { "here" } else { "last" });
                }
            }
            dirty = row.dirty;
        }
        Self {
            text,
            detail,
            line,
            git_mark: None,
            marks,
            dirty,
            // Reserve the same space for marks even on rows with none.
            mark_slot: if kind == Kind::Files { 15 } else { 8 },
        }
    }

    pub fn with_git_mark(mut self, mark: Option<char>) -> Self {
        self.git_mark = mark;
        self
    }

    /// The folder gives way first. A long name can borrow unused cells in
    /// the marks column for its line, but neither label can cut the name.
    pub fn fit(self, name_width: usize, name_column: usize, cells: usize) -> PlaceColumns {
        // Two leading cells for the marker and one quiet cell before the track.
        let right = cells.saturating_sub(1);
        let name_end = name_width.saturating_add(2);
        let fits_after_name = name_end.saturating_add(GAP);
        let dirty_w = usize::from(self.dirty);
        let marks_w = width(&self.marks);
        let marks_gap = usize::from(self.dirty && marks_w > 0);
        let tail_w = marks_w.saturating_add(marks_gap).saturating_add(dirty_w);
        let tail_start = right.saturating_sub(tail_w);
        let fits_tail = tail_w > 0 && fits_after_name <= tail_start;
        let dirty = (fits_tail && self.dirty).then_some(right);
        let marks_end = if self.dirty {
            right.saturating_sub(1 + marks_gap)
        } else {
            right
        };
        let marks = (fits_tail && marks_w > 0).then_some((marks_end, self.marks));
        let mut available = if fits_tail {
            tail_start.saturating_sub(GAP)
        } else {
            right
        };
        // Quiet Git status mark (`M`, `A`, `?`, `D`, `U`) sits just left of open/dirty marks.
        let git_end = if fits_tail {
            available
        } else {
            right
                .saturating_sub(self.mark_slot.saturating_sub(2))
                .min(available)
        };
        let git_mark = self
            .git_mark
            .filter(|_| git_end >= fits_after_name.saturating_add(1))
            .map(|ch| {
                available = git_end.saturating_sub(1).saturating_sub(GAP);
                (git_end, ch)
            });
        let needed = fits_after_name.saturating_add(self.line.len());
        let line_end = LINE_END
            .min(right.saturating_sub(self.mark_slot.saturating_add(GAP)))
            .max(needed)
            .min(available);
        let line = (!self.line.is_empty() && needed <= available).then_some((line_end, self.line));
        let folder_end = if let Some((end, number)) = &line {
            end.saturating_sub(number.len()).saturating_sub(GAP)
        } else {
            available
        };
        let folder_start = name_column.saturating_add(2).max(fits_after_name);
        let folder_room = folder_end.saturating_sub(folder_start);
        PlaceColumns {
            folder_room,
            line,
            git_mark,
            marks,
            dirty,
        }
    }
}

/// Jump columns start after the marker and its space. Distances share a
/// column even when the longest one is scrolled off the screen. The trail
/// itself is bounded (100 entries). The folder yields after the excerpt.
#[derive(Clone, Copy, Debug)]
pub struct JumpColumns {
    pub name: usize,
    pub folder: usize,
    pub excerpt: Option<usize>,
}

impl JumpColumns {
    pub fn measure(picker: &Picker, cells: u16) -> Self {
        let mut lead = 7;
        let mut place = 20;
        let mut folder = 0;
        for row in picker
            .rows
            .iter()
            .filter_map(|row| picker.jump_row(row.item))
        {
            lead = lead.max(width(&row.lead));
            let digits = row
                .line
                .checked_ilog10()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0);
            // The colon and the units digit add two to the log.
            place = place.max(width(&row.name).saturating_add(digits).saturating_add(2));
            folder = folder.max(width(&row.folder));
        }
        let name = 2usize.saturating_add(lead).saturating_add(GAP);
        let folder_start = name.saturating_add(place.min(30)).saturating_add(GAP);
        let text = if folder == 0 {
            folder_start
        } else {
            folder_start
                .saturating_add(folder.min(38))
                .saturating_add(GAP)
        };
        Self {
            name,
            folder: folder_start,
            excerpt: (text.saturating_add(10) <= usize::from(cells)).then_some(text),
        }
    }
}

/// Measure a bounded prefix with an adaptive p85 column (#1190), not the
/// viewport max: scrolling cannot move the column, and a single long outlier
/// filename cannot push every other folder path 20+ blank cells right.
pub fn file_name_column(picker: &Picker) -> usize {
    let cap = if picker.kind == Kind::Buffers { 18 } else { 22 };
    let mut widths: Vec<usize> = picker
        .rows
        .iter()
        .take(NAME_SAMPLE)
        .filter_map(|row| picker.items.get(row.item))
        .map(|item| {
            let name = if picker
                .open_row(item)
                .is_some_and(|row| row.detail.is_some())
            {
                item.text.as_str()
            } else {
                item.text.rsplit('/').next().unwrap_or_default()
            };
            width(name)
        })
        .collect();
    if widths.is_empty() {
        return 0;
    }
    widths.sort_unstable();
    let p85 = widths
        .len()
        .saturating_mul(85)
        .div_ceil(100)
        .saturating_sub(1)
        .min(widths.len().saturating_sub(1));
    widths[p85].saturating_add(GAP).min(cap)
}
