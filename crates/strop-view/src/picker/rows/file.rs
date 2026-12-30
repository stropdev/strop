//! Files and Buffers (#1054): ` STATUS.md      plans/` — the name, then its
//! folder at one column per list. A name too wide for the column is shown
//! alone and whole, as the folder view does (0102 §2.1).
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;

use super::{emphasis, finish, plain, split_match_cols};
use crate::card::row_marker;
use crate::file_name::{self, Role};
use crate::style::Tokens;
use strop_engine::view::{clip, rows::place::PlaceRow};

fn git_mark_style(t: &Tokens, ch: char) -> Style {
    let fg = match ch {
        'A' | '?' => t.diff.add,
        'D' => t.diff.del,
        'U' => t.diag.error,
        _ => t.syn.keyword,
    };
    Style::default().fg(fg).add_modifier(Modifier::BOLD)
}

/// The name bright (query matches on it emphasized), the folder in
/// `fg.secondary` on the active row and `fg.muted` on quiet rows at the
/// list's one column, elided from the left so the parent nearest the file
/// survives. A name too wide for the column is shown alone; `finish` cuts
/// it only when it is wider than the row.
pub(super) fn file_row(
    t: &Tokens,
    row: PlaceRow<'_>,
    match_cols: &[u32],
    name_column: usize,
    width: u16,
    active: bool,
) -> Line<'static> {
    let detail = row.detail;
    let label = if detail.is_none() && row.text.starts_with("ssh://") {
        file_name::Label::parse(row.text)
    } else {
        file_name::Label::local(row.text)
    };
    let (folder, name) = if detail.is_some() {
        ("", label.path.as_ref())
    } else {
        file_name::split(&label.path)
    };
    let mut spans = vec![row_marker(active, t), plain(" ", Style::default())];
    let mut name_w = clip::width(name);
    // A decoded URI is no longer in the match text's coordinates. Keep the
    // authority with the name, never in the elidable directory.
    let match_cols: &[u32] = if let Some(authority) = &label.authority {
        let prefix = format!("{authority} ");
        name_w = name_w.saturating_add(clip::width(&prefix));
        spans.push(plain(prefix, file_name::authority_style(t)));
        &[]
    } else {
        match_cols
    };
    let name_off = folder.chars().count();
    let (dir_cols, name_cols) = split_match_cols(match_cols, name_off, name_off);
    // Active row filename pops in bold; inactive rows step down slightly
    // when a query is active so matched characters stand out immediately.
    let name_base = if active && name_cols.is_empty() {
        file_name::name_style(Role::Heading, t)
    } else if !active && !match_cols.is_empty() {
        Style::default().fg(t.secondary)
    } else {
        file_name::name_style(Role::Row, t)
    };
    spans.extend(emphasis(t, name, &name_cols, name_base));
    let columns = row.fit(name_w, name_column, usize::from(width));
    let room = columns.folder_room;
    let meta_style = Style::default().fg(if active { t.secondary } else { t.muted });
    if (detail.is_some() || !folder.is_empty()) && room >= 2 {
        spans.push(plain(
            " ".repeat(name_column.saturating_sub(name_w).max(2)),
            Style::default(),
        ));
        let shown = match detail {
            Some(detail) => clip::clip_end(detail, room),
            None => clip::clip_start(folder, room),
        };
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
        spans.extend(emphasis(t, &shown, &cols, meta_style));
    }
    if let Some((right, field)) = columns.line {
        let used = spans
            .iter()
            .map(ratatui::text::Span::width)
            .fold(0, usize::saturating_add);
        let gap = right
            .saturating_sub(used)
            .saturating_sub(clip::width(&field));
        spans.push(plain(" ".repeat(gap), Style::default()));
        spans.push(plain(field, meta_style));
    }
    if let Some((right, mark)) = columns.git_mark {
        let used = spans
            .iter()
            .map(ratatui::text::Span::width)
            .fold(0, usize::saturating_add);
        let gap = right.saturating_sub(used).saturating_sub(1);
        spans.push(plain(" ".repeat(gap), Style::default()));
        spans.push(plain(mark.to_string(), git_mark_style(t, mark)));
    }
    if let Some((right, field)) = columns.marks {
        let used = spans
            .iter()
            .map(ratatui::text::Span::width)
            .fold(0, usize::saturating_add);
        let gap = right
            .saturating_sub(used)
            .saturating_sub(clip::width(&field));
        spans.push(plain(" ".repeat(gap), Style::default()));
        spans.push(plain(field, meta_style));
    }
    if let Some(right) = columns.dirty {
        let used = spans
            .iter()
            .map(ratatui::text::Span::width)
            .fold(0, usize::saturating_add);
        let gap = right.saturating_sub(used).saturating_sub(1);
        spans.push(plain(" ".repeat(gap), Style::default()));
        spans.push(plain(
            "●",
            Style::default()
                .fg(t.diag.warning)
                .add_modifier(Modifier::BOLD),
        ));
    }
    finish(t, spans, width, active)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Modifier;
    use strop_engine::view::rows::place::file_name_column;
    use strop_picker::{Item, Kind, OpenRow, Payload, Picker};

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
            PlaceRow::new("plans/STATUS.md", None, Kind::Files, true),
            &[0, 1],
            14,
            44,
            true,
        );
        let b = file_row(
            &t,
            PlaceRow::new(
                "crates/strop-engine/src/editor/lsp/status.rs",
                None,
                Kind::Files,
                true,
            ),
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
                    PlaceRow::new("plans/STATUS.md", None, Kind::Files, true),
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
            PlaceRow::new(long, None, Kind::Files, true),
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
            PlaceRow::new(&format!("src/{name}"), None, Kind::Files, true),
            &[],
            22,
            71,
            false,
        );
        assert!(text(&whole).starts_with(&format!("  {name}  src/")));
        assert!(!text(&whole).contains('…'));
        let cut = text(&file_row(
            &t,
            PlaceRow::new(&format!("src/{name}"), None, Kind::Files, true),
            &[],
            20,
            41,
            false,
        ));
        assert_eq!(cut, format!("  {}…", &name[..38]));
    }

    #[test]
    fn the_name_column_includes_the_gap_and_respects_each_lists_cap() {
        let short = picker(&[named(6)]);
        let middling = picker(&[named(6), named(18)]);
        let mut long = picker(&[named(6), named(60)]);
        assert_eq!(file_name_column(&short), 8);
        assert_eq!(file_name_column(&middling), 20);
        assert_eq!(file_name_column(&long), 22);
        long.kind = Kind::Buffers;
        assert_eq!(file_name_column(&long), 18);
        // One outlier among 10 files does not drag the p85 column out.
        let mut with_outlier: Vec<String> = (0..9).map(|_| named(10)).collect();
        with_outlier.push(named(40));
        assert_eq!(file_name_column(&picker(&with_outlier)), 12);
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
                let open = OpenRow {
                    line: 95,
                    dirty,
                    last,
                    here: false,
                    detail: None,
                    phase: None,
                };
                let row = PlaceRow::new("project/src/界.rs", Some(&open), Kind::Files, true);
                let line = file_row(&t(), row, &[], 10, width, true);
                assert_eq!(line.width(), usize::from(width));
                let shown = text(&line);
                if width >= 7 {
                    assert!(shown.starts_with("▌ 界.rs"), "{shown}");
                }
                if usize::from(width) >= 10 + clip::width(label) {
                    assert!(shown.ends_with(&format!("{label} ")), "{shown}");
                }
                if usize::from(width) >= 15 + clip::width(label) {
                    assert!(shown.contains(":95"), "{shown}");
                }
            }
        }
    }

    #[test]
    fn open_rows_share_the_line_column_and_preserve_non_file_name_offsets() {
        let mut open = OpenRow {
            line: 95,
            dirty: true,
            last: false,
            here: true,
            detail: None,
            phase: None,
        };
        for width in [79, 99] {
            let row = PlaceRow::new("docs/source.rs", Some(&open), Kind::Buffers, true);
            let line = file_row(&t(), row, &[], 18, width, false);
            let shown = text(&line);
            assert_eq!(column(&shown, "docs/"), Some(20));
            assert_eq!(column(&shown, ":95"), Some(65));
            assert!(shown.ends_with("here ● "), "{shown}");
            for (needle, ink) in [("source.rs", t().text), ("docs/", t().muted)] {
                assert_eq!(
                    line.spans
                        .iter()
                        .find(|s| s.content == needle)
                        .unwrap()
                        .style
                        .fg,
                    Some(ink)
                );
            }
        }
        open.detail = Some("terminal in strop".into());
        open.phase = Some("running".into());
        open.here = false;
        open.dirty = false;
        for (kind, label) in [(Kind::Files, "open"), (Kind::Buffers, "running")] {
            let row = PlaceRow::new("bin/sh", Some(&open), kind, false);
            let line = file_row(&t(), row, &[4, 5], 18, 47, false);
            let shown = text(&line);
            assert!(shown.starts_with("  bin/sh"), "{shown}");
            assert!(shown.contains("terminal in strop"), "{shown}");
            assert!(!shown.contains(":95"));
            assert!(shown.ends_with(&format!("{label} ")), "{shown}");
            let bold: String = line
                .spans
                .iter()
                .filter(|span| span.style.add_modifier.contains(Modifier::BOLD))
                .map(|s| s.content.as_ref())
                .collect();
            assert_eq!(bold, "sh");
        }
    }

    #[test]
    fn an_open_remote_keeps_the_authority_with_the_name() {
        let open = OpenRow {
            line: 42,
            dirty: false,
            last: false,
            here: true,
            detail: None,
            phase: None,
        };
        let row = PlaceRow::new(
            "ssh://dev@box:2299/home/dev/docs/a%20b.txt",
            Some(&open),
            Kind::Buffers,
            true,
        );
        let shown = text(&file_row(&t(), row, &[], 18, 47, false));
        assert!(shown.starts_with("  ssh:box a b.txt"), "{shown}");
        assert!(shown.contains(":42") && shown.ends_with("here "), "{shown}");
    }

    #[test]
    fn matches_stay_emphasized_on_their_own_cells() {
        let t = t();
        // `src/mod.rs`: `s` of the folder and `mo` of the name
        let line = file_row(
            &t,
            PlaceRow::new("src/mod.rs", None, Kind::Files, true),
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
