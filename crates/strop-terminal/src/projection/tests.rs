use super::*;
use crate::model::Cell;
use crate::model::Style;

fn row(text: &str, wrapped: bool) -> Arc<Row> {
    let mut end = 0;
    let cells = text
        .chars()
        .map(|symbol| {
            end += symbol.len_utf8();
            Cell {
                end: end as u32,
                width: 1,
                style: Style::default(),
            }
        })
        .collect();
    Arc::new(Row {
        text: text.into(),
        cells,
        wrapped,
    })
}

/// A long row with a single cell, so its storage cost is its text.
fn bulk(length: usize, wrapped: bool) -> Arc<Row> {
    Arc::new(Row {
        text: "a".repeat(length),
        cells: vec![Cell {
            end: length as u32,
            width: 1,
            style: Style::default(),
        }],
        wrapped,
    })
}

fn rows(texts: &[&str]) -> Vec<Arc<Row>> {
    texts.iter().map(|text| row(text, false)).collect()
}

fn history(texts: &[&str]) -> Vec<Result<Arc<Row>, Error>> {
    rows(texts).into_iter().map(Ok).collect()
}

/// A row whose heap cost is `cost` bytes while its text stays one byte.
fn heavy(total_cost: usize) -> Arc<Row> {
    let fixed = std::mem::size_of::<Row>() + 64 + std::mem::size_of::<Cell>();
    let mut text = String::with_capacity(total_cost - fixed);
    text.extend(['a']);
    let mut cells = Vec::with_capacity(1);
    cells.extend([Cell {
        end: 1,
        width: 1,
        style: Style::default(),
    }]);
    let row = Row {
        text,
        cells,
        wrapped: false,
    };
    assert_eq!(cost(&row), total_cost);
    Arc::new(row)
}

fn text(projection: &Projection) -> String {
    projection.rope.to_string()
}

#[test]
fn cost_counts_both_buffers_and_the_row_itself() {
    let mut text = String::with_capacity(10);
    text.extend(['a']);
    let mut cells = Vec::with_capacity(3);
    cells.extend([Cell {
        end: 1,
        width: 1,
        style: Style::default(),
    }]);
    let row = Row {
        text,
        cells,
        wrapped: false,
    };
    assert_eq!(
        cost(&row),
        10 + 3 * std::mem::size_of::<Cell>() + std::mem::size_of::<Row>() + 64
    );
}

#[test]
fn the_screen_replaces_the_live_tail() {
    let mut projection = Projection::default();
    projection.replace(0, [], rows(&["ab", "cd"])).unwrap();
    assert_eq!(text(&projection), "ab\ncd\n");
    assert_eq!(projection.rows.len(), 2);
    assert_eq!(projection.history, 0);
    assert_eq!(projection.rows[1].absolute_start, 3);
    projection.replace(0, [], rows(&["xyz"])).unwrap();
    assert_eq!(text(&projection), "xyz\n");
    assert_eq!(projection.rows.len(), 1);
    assert_eq!(projection.rows[0].absolute_start, 0);
}

#[test]
fn added_history_stays_above_the_screen() {
    let mut projection = Projection::default();
    projection
        .replace(0, history(&["h1", "h2"]), rows(&["s1"]))
        .unwrap();
    assert_eq!(projection.history, 2);
    assert_eq!(text(&projection), "h1\nh2\ns1\n");
    projection
        .replace(0, history(&["h3"]), rows(&["s2", "s3"]))
        .unwrap();
    assert_eq!(projection.history, 3);
    assert_eq!(text(&projection), "h1\nh2\nh3\ns2\ns3\n");
    assert_eq!(projection.rows[3].absolute_start, 9);
}

#[test]
fn retired_history_advances_the_origin() {
    let mut projection = Projection::default();
    projection
        .replace(0, history(&["h1", "h2", "h3"]), rows(&["s"]))
        .unwrap();
    projection.replace(2, [], rows(&["s"])).unwrap();
    assert_eq!(projection.history, 1);
    assert_eq!(projection.origin, 6);
    assert_eq!(text(&projection), "h3\ns\n");
    assert_eq!(projection.rows[0].absolute_start, 6);
    assert_eq!(projection.rows[1].absolute_start, 9);
}

#[test]
fn retiring_all_history_is_allowed_but_no_more() {
    let mut projection = Projection::default();
    projection
        .replace(0, history(&["h1"]), rows(&["s"]))
        .unwrap();
    assert!(matches!(
        projection.replace(2, [], rows(&["s"])),
        Err(Error::Protocol(_))
    ));
    projection.replace(1, [], rows(&["s"])).unwrap();
    assert_eq!(projection.history, 0);
    assert_eq!(text(&projection), "s\n");
}

#[test]
fn zero_retirement_changes_nothing() {
    let mut projection = Projection::default();
    projection
        .replace(0, history(&["h"]), rows(&["s"]))
        .unwrap();
    projection.drop_history(0).unwrap();
    assert_eq!(projection.history, 1);
    assert_eq!(projection.origin, 0);
    assert_eq!(text(&projection), "h\ns\n");
}

#[test]
fn wrapped_rows_continue_without_a_newline() {
    let mut projection = Projection::default();
    projection
        .replace(0, [], [row("ab", true), row("cd", false), row("e", false)])
        .unwrap();
    assert_eq!(text(&projection), "abcd\ne\n");
    assert_eq!(projection.rows[1].absolute_start, 2);
    assert_eq!(projection.rows[2].absolute_start, 5);
}

#[test]
fn a_row_larger_than_the_projection_budget_is_refused() {
    let mut projection = Projection::default();
    // Wrapped, the row is exactly the budget; with its newline it is one over.
    projection
        .replace(0, [], [bulk(MAX_PROJECTION_BYTES, true)])
        .unwrap();
    assert_eq!(projection.rope.len_bytes(), MAX_PROJECTION_BYTES);
    let mut projection = Projection::default();
    assert!(matches!(
        projection.replace(0, [], [bulk(MAX_PROJECTION_BYTES, false)]),
        Err(Error::Capacity(_))
    ));
}

#[test]
fn the_rope_budget_bounds_the_screen() {
    let mut projection = Projection::default();
    assert!(matches!(
        projection.replace(0, [], [bulk(9 << 20, false), bulk(9 << 20, false)]),
        Err(Error::Capacity(_))
    ));
}

#[test]
fn the_storage_budget_bounds_the_screen() {
    let mut projection = Projection::default();
    projection
        .replace(0, [], [heavy(ROW_STORAGE_LIMIT)])
        .unwrap();
    let mut projection = Projection::default();
    assert!(matches!(
        projection.replace(0, [], [heavy(ROW_STORAGE_LIMIT + 1)]),
        Err(Error::Capacity(_))
    ));
}

#[test]
fn replacing_the_screen_returns_its_storage() {
    let mut projection = Projection::default();
    for _ in 0..3 {
        projection
            .replace(0, [], [heavy(ROW_STORAGE_LIMIT / 2 + 1)])
            .unwrap();
    }
    assert_eq!(projection.rows.len(), 1);
}

#[test]
fn history_over_the_line_budget_is_trimmed_oldest_first() {
    let mut projection = Projection::default();
    let lines: Vec<Result<Arc<Row>, Error>> = (0..MAX_HISTORY_LINES + 1)
        .map(|index| Ok(row(&format!("{index}"), false)))
        .collect();
    projection.replace(0, lines, rows(&["s"])).unwrap();
    assert_eq!(projection.history, MAX_HISTORY_LINES);
    assert_eq!(projection.rows[0].row.text, "1");
    assert_eq!(projection.rows.len(), MAX_HISTORY_LINES + 1);
}

#[test]
fn history_at_the_line_budget_is_kept() {
    let mut projection = Projection::default();
    let lines: Vec<Result<Arc<Row>, Error>> = (0..MAX_HISTORY_LINES)
        .map(|_| Ok(row("x", false)))
        .collect();
    projection.replace(0, lines, rows(&["s"])).unwrap();
    assert_eq!(projection.history, MAX_HISTORY_LINES);
    assert_eq!(projection.origin, 0);
}

#[test]
fn history_over_the_storage_budget_is_trimmed() {
    let mut projection = Projection::default();
    projection
        .replace(0, [Ok(heavy(ROW_STORAGE_LIMIT + 1))], rows(&["s"]))
        .unwrap();
    assert_eq!(projection.history, 0);
    assert_eq!(text(&projection), "s\n");
}

#[test]
fn retiring_history_keeps_charging_for_the_remaining_rows() {
    let mut projection = Projection::default();
    let half = ROW_STORAGE_LIMIT / 2;
    projection
        .replace(0, [Ok(heavy(half)), Ok(heavy(half))], [])
        .unwrap();
    // Retiring one row frees half the budget. The extra byte on screen
    // must force the other row out too.
    projection.replace(1, [], [heavy(half + 1)]).unwrap();
    assert_eq!(projection.history, 0);
    assert_eq!(projection.origin, 4);
    assert_eq!(text(&projection), "a\n");
}

#[test]
fn history_over_the_rope_budget_is_trimmed() {
    let mut projection = Projection::default();
    projection
        .replace(0, [Ok(bulk(9 << 20, false)), Ok(bulk(9 << 20, false))], [])
        .unwrap();
    assert_eq!(projection.history, 1);
    assert_eq!(projection.rows.len(), 1);
}

#[test]
fn a_failed_history_row_is_reported() {
    let mut projection = Projection::default();
    let error = projection
        .replace(0, [Err(Error::Closed)], rows(&["s"]))
        .unwrap_err();
    assert!(matches!(error, Error::Closed));
}

#[test]
fn reset_empties_the_projection_and_moves_the_origin_past_it() {
    let mut projection = Projection::default();
    projection
        .replace(0, history(&["ab"]), rows(&["cd"]))
        .unwrap();
    projection.reset().unwrap();
    assert_eq!(projection.origin, 7);
    assert!(projection.rows.is_empty());
    assert_eq!(projection.rope.len_bytes(), 0);
    assert_eq!(projection.history, 0);
    projection.replace(0, [], rows(&["x"])).unwrap();
    assert_eq!(projection.rows[0].absolute_start, 7);
}

#[test]
fn an_exhausted_text_identity_is_an_error() {
    let mut projection = Projection {
        origin: u64::MAX,
        ..Projection::default()
    };
    assert!(matches!(projection.reset(), Err(Error::Capacity(_))));
    let mut projection = Projection {
        origin: u64::MAX - 1,
        ..Projection::default()
    };
    assert!(matches!(projection.reset(), Ok(())));
    let mut projection = Projection {
        origin: u64::MAX,
        ..Projection::default()
    };
    assert!(matches!(
        projection.replace(0, [], rows(&["a", "b"])),
        Err(Error::Capacity(_))
    ));
}

#[test]
fn history_exactly_at_the_storage_budget_is_kept() {
    let mut projection = Projection::default();
    projection
        .replace(0, [Ok(heavy(ROW_STORAGE_LIMIT))], [])
        .unwrap();
    assert_eq!(projection.history, 1);
}

#[test]
fn history_exactly_at_the_rope_budget_is_kept() {
    let mut projection = Projection::default();
    projection
        .replace(0, [Ok(bulk(MAX_PROJECTION_BYTES - 1, false))], [])
        .unwrap();
    assert_eq!(projection.history, 1);
    assert_eq!(projection.rope.len_bytes(), MAX_PROJECTION_BYTES);
}
