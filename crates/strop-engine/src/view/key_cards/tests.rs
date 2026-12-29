use super::*;
use std::collections::BTreeSet;

fn group(name: &'static str, count: usize, label: &str) -> Vec<CardRow> {
    (0..count)
        .map(|i| CardRow {
            group: name,
            ..CardRow::new(format!("a{i}"), label)
        })
        .collect()
}

fn card(rows: &[CardRow], width: u16, height: u16) -> Layout<'_> {
    layout(rows, CellRect::new(0, 0, width, height), 0, None).unwrap()
}

fn stops(layout: &Layout<'_>) -> Vec<u16> {
    let mut stops: Vec<_> = layout.rows.iter().map(|r| r.x).collect();
    stops.dedup();
    stops
}

#[test]
fn fit_the_actual_column_widths_not_repeated_copies_of_the_widest() {
    let mut rows = group("One", 2, "abcdefghijklmnopqr");
    rows.extend(group("Two", 3, "short"));
    rows.extend(group("Three", 2, "medium"));
    let wide = card(&rows, 50, 24);
    assert_eq!(wide.hidden, 0);
    assert_eq!(stops(&wide).len(), 3);
    assert_eq!(wide.area, CellRect::new(0, 18, 50, 5));
    assert_eq!(
        wide.rows
            .iter()
            .filter_map(|r| r.heading.as_deref())
            .collect::<Vec<_>>(),
        ["One", "Two", "Three"]
    );
    assert_eq!(wide.rows[0].label, "abcdefghijklmnopqr");
    assert!(wide.rows[0].label_x + 18 < wide.rows[2].x);
}

#[test]
fn stack_whole_groups_before_splitting() {
    let rows = [
        group("First", 4, "abcdefghijklmnop"),
        group("Second", 2, "abcdefghijklmnop"),
        group("Third", 2, "abcdefghijklmnop"),
    ]
    .concat();
    let fit = card(&rows, 55, 14);
    assert_eq!(fit.hidden, 0);
    assert_eq!(stops(&fit).len(), 2);
    assert_eq!(fit.rows[0].x, fit.rows[3].x);
    assert_eq!(fit.rows[4].x, fit.rows[7].x);
    assert_eq!(fit.rows[6].heading.as_deref(), Some("Third"));
    assert_eq!(fit.rows[6].y, fit.rows[5].y + 2);
}

#[test]
fn a_single_group_splits_only_at_the_height_limit_without_gaining_a_heading() {
    let rows = group("Window", 11, "move pane");
    let tall = card(&rows, 100, 24);
    assert_eq!(stops(&tall), [2]);
    assert_eq!(tall.area.height, 12);
    let short = card(&rows, 100, 22);
    assert_eq!(stops(&short).len(), 2);
    assert_eq!(short.area.height, 7);
    assert_eq!(short.hidden, 0);
    assert!(tall
        .rows
        .iter()
        .chain(&short.rows)
        .all(|r| r.heading.is_none()));
}

#[test]
fn a_split_group_repeats_its_heading_in_the_next_column() {
    let rows = [group("First", 6, "first"), group("Second", 3, "last")].concat();
    let fit = card(&rows, 80, 12);
    assert_eq!(fit.hidden, 0);
    assert_eq!(stops(&fit).len(), 3);
    let headings: Vec<_> = fit
        .rows
        .iter()
        .filter_map(|row| row.heading.as_deref())
        .collect();
    assert_eq!(headings, ["First", "First", "Second"]);
    assert_eq!(fit.area.height, 5);
}

#[test]
fn at_48_columns_count_only_hidden_choices_not_headings() {
    let rows = [
        group("First", 8, "find"),
        group("Second", 6, "edit"),
        group("Third", 5, "open"),
    ]
    .concat();
    let narrow = card(&rows, 48, 30);
    assert_eq!(stops(&narrow), [2]);
    assert_eq!(narrow.area, CellRect::new(0, 14, 48, 15));
    assert_eq!(narrow.rows.len(), 11);
    assert_eq!(narrow.rows[8].heading.as_deref(), Some("Second"));
    assert_eq!(narrow.hidden, 8);
    // A heading alone never consumes the last free line.
    let tight = card(&rows, 48, 24);
    assert_eq!(tight.rows.len(), 8);
    assert_eq!(tight.hidden, 11);
    assert_eq!(tight.area.height, 11);
}

#[test]
fn only_consecutive_digits_with_the_same_meaning_fold() {
    let mut rows: Vec<_> = [1, 2, 4, 5, 6, 7, 8]
        .map(|d| CardRow::new(d.to_string(), "pane"))
        .into();
    rows[3].label = "tab".into();
    rows[4].live = false;
    rows[5].group = "Move";
    rows[6].group = "Move";
    let fit = card(&rows, 100, 24);
    assert_eq!(
        fit.rows.iter().map(|r| r.key.as_ref()).collect::<Vec<_>>(),
        ["1-2", "4", "5", "6", "7-8"]
    );
    assert_eq!(fit.rows[3].label, "pane (soon)");
    assert_eq!(card(&rows, 48, 8).hidden, 4);
}

#[test]
fn live_previews_clip_at_whole_printable_graphemes() {
    let rows = [CardRow::new("界", "e\u{301}\t界界界xyz")];
    let narrow = card(&rows, 12, 12);
    assert_eq!(narrow.rows[0].label_x, 6);
    assert_eq!(narrow.rows[0].label, "e\u{301}�界…");
    assert_eq!(card(&rows, 24, 12).rows[0].label, "e\u{301}�界界界xyz");
}

#[test]
fn dock_above_the_echo_or_move_above_the_caret_with_it() {
    let rows = group("One", 3, "find");
    let frame = CellRect::new(4, 2, 60, 20);
    for (caret, top) in [(None, 15), (Some(14), 15), (Some(15), 11), (Some(20), 14)] {
        let fit = layout(&rows, frame, 2, caret).unwrap();
        assert_eq!(fit.area, CellRect::new(4, top, 60, 4));
        assert_eq!(fit.rows[0].x, 6);
    }
}

#[test]
fn positions_are_disjoint_in_order_and_clear_of_the_caret() {
    let rows = [
        group("One", 4, "界界界"),
        group("Two", 7, "a wider label"),
        group("Three", 3, "last"),
    ]
    .concat();
    for w in [12, 32, 48, 49, 52, 60, 100] {
        for h in [6, 9, 12, 16, 30] {
            for caret in 0..h - 1 {
                let Some(fit) = layout(&rows, CellRect::new(0, 0, w, h), 1, Some(caret)) else {
                    assert!(h <= 6);
                    continue;
                };
                let bottom = fit.area.y + fit.area.height;
                assert!(bottom <= h - 2);
                assert!(fit.area.height <= h / 2);
                assert!(!(fit.area.y..bottom).contains(&caret));
                assert_eq!(fit.rows.len() + fit.hidden, rows.len());
                let mut occupied = BTreeSet::new();
                let mut check = |x, y, text: &str| {
                    assert!(y > fit.area.y && y < bottom - u16::from(fit.hidden > 0));
                    for dx in 0..width(text) as u16 {
                        assert!(x + dx < w && occupied.insert((x + dx, y)));
                    }
                };
                for (row, source) in fit.rows.iter().zip(&rows) {
                    assert_eq!(row.key.as_ref(), source.key.as_str());
                    if let Some(name) = &row.heading {
                        assert_eq!(name.as_ref(), source.group);
                        check(row.x, row.y - 1, name);
                    }
                    check(row.x, row.y, &row.key);
                    check(row.label_x, row.y, &row.label);
                }
            }
        }
    }
}

#[test]
fn no_card_when_there_is_no_legible_area_or_no_choice() {
    let rows = [CardRow::new("a", "action")];
    assert!(layout(&[], CellRect::new(0, 0, 100, 30), 0, None).is_none());
    for (w, h) in [(0, 0), (11, 20), (60, 5)] {
        assert!(layout(&rows, CellRect::new(0, 0, w, h), 0, None).is_none());
    }
}
