//! The picker's results list as display lines: which logical row each line
//! belongs to. The painter draws exactly these lines and a click on the list
//! reads the same ones (`row_at`), so a click and a drawn row cannot
//! disagree, rows of two or three lines included (mouse RFC, #360).
//!
//! One line per row, except in Search: a header line opens each file's group
//! of hits, and a hit takes a second line while With shows (`replace`).

use strop_picker::{Kind, Payload, Picker};

/// What one display line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The file heading above a Search group; a click on it picks the
    /// group's first shown hit.
    Header,
    /// Line `n` of the row (0 is the first).
    Row(usize),
}

/// One display line of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// The index into `picker.rows` the line belongs to.
    pub row: usize,
    pub part: Part,
}

/// The first row the list shows in `height` lines.
pub fn first_row(picker: &Picker, height: usize) -> usize {
    if picker.kind == Kind::Search {
        picker.scroll_top
    } else {
        // A click within a scrolled list must not move that row out from
        // under the second press. Reclaim blank space on a taller resize.
        let len = picker.rows.len();
        let top = strop_kernel::viewport::clamp_top(picker.scroll_top, height, len);
        strop_kernel::viewport::follow(top, picker.selected, height, len)
    }
}

/// One header per run of files, plus the hit and any replacement. The
/// same run costs one header whether measured forwards or backwards.
fn shape<'a>(
    picker: &'a Picker,
    row: usize,
    replace: bool,
    last_file: &mut Option<&'a std::path::Path>,
) -> Option<(bool, usize)> {
    let entry = picker.rows.get(row)?;
    let item = picker.items.get(entry.item)?;
    if let (Kind::Search, Payload::Grep { location, .. }) = (picker.kind, &item.payload) {
        let path = location.path.as_path();
        let header = last_file.replace(path) != Some(path);
        Some((header, 1usize.saturating_add(usize::from(replace))))
    } else {
        Some((false, 1))
    }
}

/// Number of display lines, bounded by the largest useful answer. Do not
/// walk the catalog or allocate the line plan just to size a list.
pub fn display_height(picker: &Picker, limit: usize) -> usize {
    if picker.kind != Kind::Search || picker.rows.len() >= limit {
        return picker.rows.len().min(limit);
    }
    let mut last_file = None;
    let mut height = 0usize;
    for row in 0..picker.rows.len() {
        if let Some((header, body)) = shape(picker, row, picker.replacement_visible, &mut last_file)
        {
            height = height
                .saturating_add(body)
                .saturating_add(usize::from(header));
            if height >= limit {
                return limit;
            }
        }
    }
    height
}

/// How many logical rows ending at the selection fit. The first displayed
/// hit always reopens its group, even when we start part way through it.
pub fn visible_search_rows(picker: &Picker, height: usize) -> usize {
    debug_assert_eq!(picker.kind, Kind::Search);
    let mut last_file = None;
    let mut remaining = height;
    let mut count = 0usize;
    for row in (0..=picker.selected).rev() {
        let Some((header, body)) = shape(picker, row, picker.replacement_visible, &mut last_file)
        else {
            break;
        };
        let Some(rest) = remaining.checked_sub(body.saturating_add(usize::from(header))) else {
            break;
        };
        remaining = rest;
        count = count.saturating_add(1);
    }
    count.max(1)
}

/// The lines of a list `height` lines tall, top first.
pub fn lines(picker: &Picker, replace: bool, height: usize) -> Vec<Line> {
    let mut out = Vec::with_capacity(height);
    let mut last_file = None;
    for row in first_row(picker, height)..picker.rows.len() {
        if out.len() >= height {
            break;
        }
        let Some((header, body)) = shape(picker, row, replace, &mut last_file) else {
            continue;
        };
        // In a one-line viewport prefer the selected hit to its heading.
        if header && height > 1 {
            out.push(Line {
                row,
                part: Part::Header,
            });
        }
        for n in 0..body {
            out.push(Line {
                row,
                part: Part::Row(n),
            });
        }
    }
    out.truncate(height);
    out
}

/// The row whose line is at offset `line` from the list's top.
pub fn row_at(picker: &Picker, replace: bool, height: usize, line: usize) -> Option<usize> {
    lines(picker, replace, height)
        .get(line)
        .map(|line| line.row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use strop_picker::Item;

    fn hit(path: &str, line: usize) -> Item {
        Item {
            badge: None,
            text: format!("{path}:{line}"),
            payload: Payload::Grep {
                location: strop_workspace::ResourceLocation::local(PathBuf::from(path)),
                line,
                col: 0,
                match_len: 1,
                line_text: "x".into(),
            },
            facts: Default::default(),
        }
    }

    fn ranked(mut picker: Picker) -> Picker {
        let ranking = strop_picker::rank::rank(&picker.filter_request(), || false)
            .unwrap()
            .unwrap();
        assert!(picker.install_ranking(ranking));
        picker
    }

    fn file(name: &str) -> Item {
        Item {
            badge: None,
            text: name.into(),
            payload: Payload::File(PathBuf::from(name)),
            facts: Default::default(),
        }
    }

    #[test]
    fn a_plain_list_is_a_line_a_row_following_the_selection() {
        let items: Vec<Item> = (0..10).map(|k| file(&format!("f{k}"))).collect();
        let mut picker = ranked(Picker::new(Kind::Files, items, false));
        assert_eq!(row_at(&picker, false, 4, 3), Some(3));
        assert_eq!(row_at(&picker, false, 4, 4), None);
        // the window that ends on the selection
        picker.select(7);
        assert_eq!(row_at(&picker, false, 4, 0), Some(4));
        assert_eq!(row_at(&picker, false, 4, 3), Some(7));
        picker.reveal_selected(4);
        picker.select(4);
        assert_eq!(row_at(&picker, false, 4, 0), Some(4));
        assert_eq!(row_at(&picker, false, 20, 9), Some(9));
        assert_eq!(row_at(&picker, false, 20, 10), None);
    }

    #[test]
    fn a_search_group_has_a_header_and_hits_of_two_lines_while_with_shows() {
        let items = vec![hit("a.rs", 1), hit("a.rs", 2), hit("b.rs", 3)];
        let picker = ranked(Picker::search(items, false, false));
        let rows = |replace| -> Vec<(usize, Part)> {
            lines(&picker, replace, 20)
                .into_iter()
                .map(|line| (line.row, line.part))
                .collect()
        };
        assert_eq!(
            rows(false),
            [
                (0, Part::Header),
                (0, Part::Row(0)),
                (1, Part::Row(0)),
                (2, Part::Header),
                (2, Part::Row(0)),
            ]
        );
        assert_eq!(
            rows(true),
            [
                (0, Part::Header),
                (0, Part::Row(0)),
                (0, Part::Row(1)),
                (1, Part::Row(0)),
                (1, Part::Row(1)),
                (2, Part::Header),
                (2, Part::Row(0)),
                (2, Part::Row(1)),
            ]
        );
        // a click on a header picks its group's first hit, on a hit's
        // second line the hit; a list that ends mid-row ends there
        assert_eq!(row_at(&picker, true, 20, 0), Some(0));
        assert_eq!(row_at(&picker, true, 20, 4), Some(1));
        assert_eq!(lines(&picker, true, 3).len(), 3);
        assert_eq!(row_at(&picker, true, 20, 8), None);
    }

    #[test]
    fn measured_and_visible_rows_follow_the_display_lines() {
        let items = vec![hit("a.rs", 1), hit("a.rs", 2), hit("b.rs", 3)];
        for replace in [false, true] {
            let mut picker = ranked(Picker::search(items.clone(), false, replace));
            let full = if replace { 8 } else { 5 };
            for height in 1..=10 {
                assert_eq!(display_height(&picker, height), full.min(height));
                for selected in 0..3 {
                    picker.select(selected);
                    let visible = visible_search_rows(&picker, height);
                    picker.reveal_selected(visible);
                    let plan = lines(&picker, replace, height);
                    assert!(
                        plan.contains(&Line {
                            row: selected,
                            part: Part::Row(0)
                        }),
                        "{plan:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_list_starts_at_the_scroll_top_and_reopens_the_header() {
        let items = vec![hit("a.rs", 1), hit("a.rs", 2), hit("a.rs", 3)];
        let mut picker = ranked(Picker::search(items, false, false));
        picker.scroll_top = 1;
        let plan = lines(&picker, false, 20);
        assert_eq!(
            plan[0],
            Line {
                row: 1,
                part: Part::Header
            }
        );
        assert_eq!(plan.len(), 3);
    }
}
