//! File finder rows (0106): ` STATUS.md      plans/` — the name, then its
//! folder at one column per list. A name too wide for the column is shown
//! alone and whole, as the folder view does (0102 §2.1).
use ratatui::style::Style;
use ratatui::text::Line;

use super::{emphasis, finish, plain, split_match_cols};
use crate::card::row_marker;
use crate::file_name::{self, Role};
use crate::style::Tokens;
use strop_paint::{clip, rows::place::PlaceRow};

/// The name bright (query matches on it emphasized), the folder in
/// `fg.secondary` at the list's one column, elided from the left so the
/// parent nearest the file survives. A name too wide for the column is
/// shown alone; `finish` cuts it only when it is wider than the row.
pub(super) fn file_row(
    t: &Tokens,
    row: PlaceRow<'_>,
    match_cols: &[u32],
    name_column: usize,
    width: u16,
    active: bool,
) -> Line<'static> {
    let name = row.name;
    let name_off = row.folder.chars().count();
    let (dir_cols, name_cols) = split_match_cols(match_cols, name_off, name_off);
    // Keep one quiet cell between the last mark and the scrollbar.
    let right = usize::from(width).saturating_sub(1);
    let budget = right.saturating_sub(2);
    let mut spans = vec![row_marker(active, t), plain(" ", Style::default())];
    let name_w = clip::width(name);
    spans.extend(emphasis(
        t,
        name,
        &name_cols,
        file_name::name_style(Role::Row, t),
    ));
    let (room, marks) = row.fit(name_column, budget);
    if !row.folder.is_empty() && room >= 2 {
        spans.push(plain(
            " ".repeat(name_column.saturating_sub(name_w)),
            Style::default(),
        ));
        let shown = clip::clip_start(row.folder, room);
        let mut cols = dir_cols;
        // The ellipsis occupies one character; the tail still lines up
        // with the end of the original directory, including its slash.
        if let Some(hidden) = name_off
            .checked_sub(shown.chars().count())
            .filter(|n| *n > 0)
        {
            let shift = u32::try_from(hidden).unwrap_or(u32::MAX);
            cols.retain_mut(|col| {
                *col = col.saturating_sub(shift);
                *col != 0
            });
        }
        spans.extend(emphasis(t, &shown, &cols, file_name::dir_style(t)));
    }
    if !marks.is_empty() {
        let used = spans
            .iter()
            .map(ratatui::text::Span::width)
            .fold(0, usize::saturating_add);
        let gap = right
            .saturating_sub(used)
            .saturating_sub(clip::width(marks));
        spans.push(plain(" ".repeat(gap), Style::default()));
        spans.push(plain(marks, Style::default().fg(t.secondary)));
    }
    finish(t, spans, width, active)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Modifier;
    use strop_paint::rows::place::file_name_column;
    use strop_picker::{rank::OpenFile, Item, Kind, Payload, Picker};

    fn t() -> Tokens {
        Tokens::new(strop_core::theme::ThemeId::Copper)
    }

    fn text(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    /// The cell (char) index where `needle` starts in a row's text.
    fn column(text: &str, needle: &str) -> Option<usize> {
        text.find(needle).map(|byte| text[..byte].chars().count())
    }

    fn picker(names: &[String]) -> Picker {
        let items = names
            .iter()
            .map(|name| {
                let path = format!("src/{name}");
                Item {
                    badge: None,
                    payload: Payload::File(path.clone().into()),
                    text: path,
                    facts: Default::default(),
                }
            })
            .collect();
        let mut picker = Picker::new(Kind::Files, items, false);
        let ranking = strop_picker::rank::rank(&picker.filter_request(), || false)
            .unwrap()
            .unwrap();
        assert!(picker.install_ranking(ranking));
        assert_eq!(picker.rows.len(), names.len());
        picker
    }

    fn named(cells: usize) -> String {
        "n".repeat(cells)
    }

    #[test]
    fn the_name_leads_and_its_folder_stands_at_the_lists_one_column() {
        let t = t();
        let a = file_row(
            &t,
            PlaceRow::file("plans/STATUS.md", None),
            &[0, 1],
            14,
            44,
            true,
        );
        let b = file_row(
            &t,
            PlaceRow::file("crates/strop-engine/src/editor/lsp/status.rs", None),
            &[],
            14,
            44,
            false,
        );
        let (a_text, b_text) = (text(&a), text(&b));
        assert!(a_text.starts_with("▌ STATUS.md"), "{a_text:?}");
        assert_eq!(column(&a_text, "plans/"), Some(16));
        assert_eq!(column(&b_text, "…"), Some(16), "{b_text:?}");
        assert!(b_text.contains("lsp/"), "elided from the left: {b_text:?}");
        assert_eq!(a.width(), 44);
        for width in 0..30 {
            assert!(
                file_row(
                    &t,
                    PlaceRow::file("plans/STATUS.md", None),
                    &[],
                    14,
                    width,
                    true
                )
                .width()
                    <= width as usize
            );
        }
    }

    #[test]
    fn a_name_too_wide_for_the_column_stands_alone_and_whole() {
        let t = t();
        let long = "plans/0081-product-coherence-and-workspace-experience-handoff.md";
        let cut = text(&file_row(
            &t,
            PlaceRow::file(long, None),
            &[],
            14,
            44,
            false,
        ));
        assert_eq!(
            cut,
            format!(
                "  {}…",
                &"0081-product-coherence-and-workspace-experience-handoff.md"[..41]
            )
        );
        assert!(!cut.contains('/'));

        let name = named(58);
        let whole = file_row(
            &t,
            PlaceRow::file(&format!("src/{name}"), None),
            &[],
            35,
            71,
            false,
        );
        assert!(text(&whole).starts_with(&format!("  {name}")));
        assert!(!text(&whole).contains('/'));
        assert!(!text(&whole).contains('…'));
        let cut = text(&file_row(
            &t,
            PlaceRow::file(&format!("src/{name}"), None),
            &[],
            20,
            41,
            false,
        ));
        assert_eq!(cut, format!("  {}…", &name[..38]));
    }

    #[test]
    fn the_name_column_stops_at_thirty_cells_including_the_gap() {
        let short = picker(&[named(6)]);
        let middling = picker(&[named(6), named(24)]);
        let long = picker(&[named(6), named(60)]);
        assert_eq!(file_name_column(&short), 8);
        assert_eq!(file_name_column(&middling), 26);
        assert_eq!(file_name_column(&long), 30);
        let mut deep: Vec<String> = (0..300).map(|_| named(6)).collect();
        deep[299] = named(60);
        assert_eq!(file_name_column(&picker(&deep)), 8, "past row 256");
    }

    #[test]
    fn file_marks_align_right_and_never_cut_the_name() {
        for (last, dirty, label) in [
            (true, true, "open · last ●"),
            (true, false, "open · last"),
            (false, true, "open ●"),
            (false, false, "open"),
        ] {
            for width in 0..=100 {
                let row = PlaceRow::file("project/src/界.rs", Some(OpenFile { last, dirty }));
                let line = file_row(&t(), row, &[], 10, width, true);
                assert_eq!(line.width(), usize::from(width));
                let shown = text(&line);
                if width >= 7 {
                    assert!(shown.starts_with("▌ 界.rs"), "{shown}");
                }
                if usize::from(width) >= 10 + clip::width(label) {
                    assert!(shown.ends_with(&format!("{label} ")), "{shown}");
                }
            }
        }
    }

    #[test]
    fn matches_stay_emphasized_on_their_own_cells() {
        let t = t();
        // `src/mod.rs`: `s` of the folder and `mo` of the name
        let line = file_row(
            &t,
            PlaceRow::file("src/mod.rs", None),
            &[0, 4, 5],
            12,
            40,
            false,
        );
        let mut cells = Vec::new();
        for span in &line.spans {
            let bold = span.style.add_modifier.contains(Modifier::BOLD);
            for c in span.content.chars() {
                cells.push((c, bold));
            }
        }
        let bold: Vec<usize> = (0..cells.len()).filter(|&i| cells[i].1).collect();
        assert_eq!(bold, vec![2, 3, 14], "{cells:?}");
        assert_eq!(cells[14].0, 's');
    }
}
