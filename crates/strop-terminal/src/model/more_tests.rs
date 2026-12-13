use super::tests::full_frame;
use super::*;
use serde_json::{json, Value};

fn cell(end: u32, width: u8) -> Cell {
    Cell {
        end,
        width,
        style: Style::default(),
    }
}

fn wide_row() -> Row {
    // "a", a wide glyph and its continuation, "b".
    Row {
        text: "a\u{3042}b".into(),
        cells: vec![cell(1, 1), cell(4, 2), cell(4, 0), cell(5, 1)],
        wrapped: false,
    }
}

#[test]
fn session_ids_keep_their_value() {
    assert_eq!(SessionId::new(9).get(), 9);
    assert_eq!(SessionId::new(0).get(), 0);
}

#[test]
fn geometry_is_valid_within_the_limits_only() {
    let at = |columns, rows| Geometry {
        columns,
        rows,
        revision: 0,
    };
    assert!(at(1, 1).valid());
    assert!(at(MAX_COLUMNS, MAX_ROWS).valid());
    assert!(!at(0, 1).valid());
    assert!(!at(1, 0).valid());
    assert!(!at(MAX_COLUMNS + 1, 1).valid());
    assert!(!at(1, MAX_ROWS + 1).valid());
}

#[test]
fn phases_say_whether_the_process_is_live() {
    for phase in [Phase::Starting, Phase::Running, Phase::Closing] {
        assert!(phase.live());
        assert!(phase.ended().is_none());
    }
    let exited = Phase::Exited {
        code: Some(3),
        signal: None,
    };
    assert!(!exited.live());
    assert_eq!(
        exited.ended(),
        Some(Ended::Exited {
            code: Some(3),
            signal: None
        })
    );
    let failed = Phase::Failed("boom".into());
    assert!(!failed.live());
    assert_eq!(failed.ended(), Some(Ended::Failed("boom")));
}

#[test]
fn a_row_resolves_symbols_per_column() {
    let row = wide_row();
    assert_eq!(row.symbol(0), Some("a"));
    assert_eq!(row.symbol(1), Some("\u{3042}"));
    assert_eq!(row.symbol(2), Some(""));
    assert_eq!(row.symbol(3), Some("b"));
    assert_eq!(row.symbol(4), None);
}

#[test]
fn a_row_resolves_byte_offsets_and_snaps_off_continuations() {
    let row = wide_row();
    assert_eq!(row.byte_at(0), 0);
    assert_eq!(row.byte_at(1), 1);
    // A continuation cell snaps back to its glyph's start.
    assert_eq!(row.byte_at(2), 1);
    assert_eq!(row.byte_at(3), 4);
    assert_eq!(row.byte_at(4), 5);
    assert_eq!(row.byte_at(99), 5);
    assert_eq!(
        Row {
            text: String::new(),
            cells: Vec::new(),
            wrapped: false
        }
        .byte_at(3),
        0
    );
}

#[test]
fn the_cursor_byte_follows_the_cursor_cell() {
    let mut frame = full_frame(4, &["abcd", "efgh"]);
    frame.cursor.row = 1;
    frame.cursor.column = 2;
    // Row 1 starts at byte 5.
    assert_eq!(frame.cursor_byte(), 7);
    frame.cursor.row = 0;
    frame.cursor.column = 3;
    assert_eq!(frame.cursor_byte(), 3);
}

#[test]
fn the_cursor_byte_skips_history_and_honours_the_origin() {
    let mut frame = full_frame(4, &["abcd", "efgh"]);
    frame.history_rows = 1;
    frame.geometry.rows = 1;
    frame.cursor.row = 0;
    frame.cursor.column = 1;
    assert_eq!(frame.cursor_byte(), 6);
    // Shift the whole identity space: the byte is relative to the origin.
    frame.origin = 100;
    let shifted: imbl::Vector<ProjectedRow> = frame
        .rows
        .iter()
        .map(|entry| ProjectedRow {
            absolute_start: entry.absolute_start + 100,
            row: entry.row.clone(),
        })
        .collect();
    frame.rows = shifted;
    assert_eq!(frame.cursor_byte(), 6);
    frame.cursor.row = 7;
    assert_eq!(frame.cursor_byte(), 0);
}

fn refused(edit: impl FnOnce(&mut Frame)) {
    let mut frame = full_frame(3, &["abc", "def"]);
    frame.validate().unwrap();
    edit(&mut frame);
    assert!(frame.validate().is_err());
}

#[test]
fn a_frame_with_the_wrong_geometry_is_refused() {
    refused(|f| f.geometry.columns = 0);
    refused(|f| f.geometry.rows = 0);
    refused(|f| f.geometry.columns = MAX_COLUMNS + 1);
    refused(|f| f.geometry.rows = MAX_ROWS + 1);
    refused(|f| f.geometry.rows = 3);
    refused(|f| f.geometry.columns = 4);
}

#[test]
fn a_frame_needs_the_full_palette() {
    refused(|f| {
        let mut palette = (*f.palette).clone();
        palette.colors.pop();
        f.palette = Arc::new(palette);
    });
    refused(|f| {
        let mut palette = (*f.palette).clone();
        palette.colors.push(palette.colors[0]);
        f.palette = Arc::new(palette);
    });
}

#[test]
fn the_history_line_bound_is_inclusive() {
    let lines = vec!["ab"; MAX_HISTORY_LINES + 30];
    let frame = full_frame(2, &lines);
    assert_eq!(frame.history_rows, MAX_HISTORY_LINES);
    frame.validate().unwrap();
    let lines = vec!["ab"; MAX_HISTORY_LINES + 31];
    let frame = full_frame(2, &lines);
    assert!(frame.validate().is_err());
}

#[test]
fn the_cursor_must_lie_inside_the_geometry() {
    refused(|f| f.cursor.column = 3);
    refused(|f| f.cursor.column = 4);
    refused(|f| f.cursor.row = 2);
    let mut frame = full_frame(3, &["abc", "def"]);
    frame.cursor.column = 2;
    frame.cursor.row = 1;
    frame.validate().unwrap();
}

#[test]
fn history_rows_must_match_the_row_count() {
    refused(|f| f.history_rows = 1);
    refused(|f| {
        f.rows.pop_back();
    });
}

#[test]
fn the_projection_byte_limit_is_inclusive_on_the_wire_and_in_memory() {
    // Full wrapped rows fill the projection. A final hard break costs one more byte.
    let count = MAX_PROJECTION_BYTES / MAX_ROW_BYTES;
    let mut wire = with_rows(vec![repeated(count as u64 - 1, 0), repeated(1, 1)], 2);
    wire["geometry"]["columns"] = json!(1);
    wire["geometry"]["rows"] = json!(count);
    let row = json!({"cells": [run(1, 1, &"x".repeat(MAX_ROW_BYTES))], "wrapped": true});
    wire["dictionary"] = json!([row, row]);
    let mut frame = decode(&wire).unwrap();
    assert_eq!(frame.projection.len_bytes(), MAX_PROJECTION_BYTES);
    frame.validate().unwrap();

    wire["dictionary"][1]["wrapped"] = json!(false);
    assert!(decode(&wire).is_err());
    Arc::make_mut(&mut frame.rows.back_mut().unwrap().row).wrapped = false;
    frame.projection.append(ropey::Rope::from_str("\n"));
    assert!(frame.validate().is_err());
}

#[test]
fn rows_must_sit_where_the_origin_says() {
    refused(|f| f.origin = 1);
    refused(|f| {
        let entry = f.rows[1].clone();
        f.rows.set(
            1,
            ProjectedRow {
                absolute_start: entry.absolute_start + 1,
                row: entry.row,
            },
        );
    });
}

#[test]
fn rows_must_span_the_columns() {
    refused(|f| {
        let mut row = (*f.rows[0].row).clone();
        row.cells.pop();
        f.rows.set(
            0,
            ProjectedRow {
                absolute_start: 0,
                row: Arc::new(row),
            },
        );
    });
}

fn one_row_frame(row: Row, columns: u16) -> Frame {
    let mut frame = full_frame(columns, &["x"]);
    frame.geometry.columns = columns;
    frame.projection = ropey::Rope::from_str(&format!(
        "{}{}",
        row.text,
        if row.wrapped { "" } else { "\n" }
    ));
    frame.rows = imbl::Vector::unit(ProjectedRow {
        absolute_start: 0,
        row: Arc::new(row),
    });
    frame
}

#[test]
fn a_row_of_the_row_byte_limit_is_valid_and_one_over_is_not() {
    let valid = Row {
        text: "a".repeat(MAX_ROW_BYTES),
        cells: vec![cell(MAX_ROW_BYTES as u32, 1)],
        wrapped: false,
    };
    one_row_frame(valid, 1).validate().unwrap();
    let over = Row {
        text: "a".repeat(MAX_ROW_BYTES + 1),
        cells: vec![cell(MAX_ROW_BYTES as u32 + 1, 1)],
        wrapped: false,
    };
    assert!(one_row_frame(over, 1).validate().is_err());
}

fn cell_mapping_is_refused(text: &str, cells: Vec<Cell>) {
    let columns = cells.len() as u16;
    let row = Row {
        text: text.into(),
        cells,
        wrapped: false,
    };
    assert!(one_row_frame(row, columns).validate().is_err(), "{text:?}");
}

#[test]
fn invalid_cell_mappings_are_refused() {
    // The end moves backwards.
    cell_mapping_is_refused("abc", vec![cell(2, 1), cell(1, 1), cell(3, 1)]);
    // The end splits a glyph.
    cell_mapping_is_refused("\u{3042}", vec![cell(1, 1), cell(3, 1)]);
    // Wider than two cells.
    cell_mapping_is_refused("a", vec![cell(1, 3)]);
    // A continuation that moves the end.
    cell_mapping_is_refused(
        "a\u{3042}b",
        vec![cell(1, 1), cell(4, 2), cell(5, 0), cell(5, 1)],
    );
    // A continuation with no wide glyph before it.
    cell_mapping_is_refused("ab", vec![cell(1, 1), cell(1, 0), cell(2, 1)]);
    // A continuation in the first column.
    cell_mapping_is_refused("a", vec![cell(0, 0), cell(1, 1)]);
    // A visible cell with an empty symbol.
    cell_mapping_is_refused("a", vec![cell(1, 1), cell(1, 1)]);
    // A wide glyph with no continuation.
    cell_mapping_is_refused("\u{3042}a", vec![cell(3, 2), cell(4, 1)]);
    cell_mapping_is_refused("a\u{3042}", vec![cell(1, 1), cell(4, 2)]);
    // The cells stop short of the text.
    cell_mapping_is_refused("abc", vec![cell(1, 1), cell(2, 1)]);
}

#[test]
fn a_wide_glyph_owns_all_its_bytes_and_skips_the_continuation() {
    let frame = one_row_frame(wide_row(), 4);
    frame.validate().unwrap();
    for byte in 1..4 {
        assert_eq!(frame.cell_at_byte(byte), Some(&cell(4, 2)));
    }
    assert_eq!(frame.cell_at_byte(4), Some(&cell(5, 1)));
}

#[test]
fn the_projection_must_equal_the_rows() {
    refused(|f| f.projection = ropey::Rope::from_str("abc\ndeX\n"));
    refused(|f| f.projection = ropey::Rope::from_str("abc\ndef\nextra"));
    refused(|f| f.projection = ropey::Rope::from_str("abc\ndef"));
    let mut wrapped = full_frame(3, &["abc"]);
    let row = Row {
        text: "abc".into(),
        cells: wrapped.rows[0].row.cells.clone(),
        wrapped: true,
    };
    wrapped.rows = imbl::Vector::unit(ProjectedRow {
        absolute_start: 0,
        row: Arc::new(row),
    });
    wrapped.projection = ropey::Rope::from_str("abc");
    wrapped.validate().unwrap();
}

#[test]
fn bytes_resolve_to_their_cells() {
    let frame = full_frame(3, &["abc", "def"]);
    let end = |byte| frame.cell_at_byte(byte).map(|cell| cell.end);
    assert_eq!(end(0), Some(1));
    assert_eq!(end(1), Some(2));
    assert_eq!(end(2), Some(3));
    // The newline sits past the last cell.
    assert_eq!(end(3), None);
    assert_eq!(end(4), Some(1));
    assert_eq!(end(6), Some(3));
    assert_eq!(end(7), None);
    assert_eq!(end(8), None);
    assert_eq!(end(1000), None);
}

#[test]
fn bytes_resolve_against_a_shifted_origin_and_many_rows() {
    let lines: Vec<&str> = vec!["ab"; 41];
    let mut frame = full_frame(2, &lines);
    frame.origin = 1000;
    frame.rows = frame
        .rows
        .iter()
        .map(|entry| ProjectedRow {
            absolute_start: entry.absolute_start + 1000,
            row: entry.row.clone(),
        })
        .collect();
    for (row, start) in (0..41).map(|row| (row, row * 3)) {
        assert_eq!(
            frame.cell_at_byte(start).map(|cell| cell.end),
            Some(1),
            "row {row}"
        );
        assert_eq!(
            frame.cell_at_byte(start + 1).map(|cell| cell.end),
            Some(2),
            "row {row}"
        );
        assert_eq!(
            frame.cell_at_byte(start + 2).map(|cell| cell.end),
            None,
            "row {row}"
        );
    }
}

fn frame_json(frame: &Frame) -> Value {
    serde_json::to_value(frame).unwrap()
}

fn decode(value: &Value) -> Result<Frame, serde_json::Error> {
    serde_json::from_value(value.clone())
}

#[test]
fn runs_of_equal_rows_share_one_dictionary_entry() {
    let frame = full_frame(2, &["aa", "aa", "bb", "bb", "aa", "cc"]);
    let wire = frame_json(&frame);
    assert_eq!(wire["dictionary"].as_array().unwrap().len(), 2);
    assert_eq!(wire["rows"].as_array().unwrap().len(), 4);
    assert_eq!(wire["rows"][0], json!({"repeat": 2, "index": 0}));
    assert_eq!(wire["rows"][1], json!({"repeat": 2, "index": 1}));
    assert_eq!(wire["rows"][2], json!({"repeat": 1, "index": 0}));
    assert!(wire["rows"][3]["cells"].is_array());
    let decoded = decode(&wire).unwrap();
    decoded.validate().unwrap();
    assert_eq!(decoded.projection.to_string(), frame.projection.to_string());
}

#[test]
fn a_frame_without_repeats_has_no_dictionary() {
    let wire = frame_json(&full_frame(2, &["aa", "bb"]));
    assert!(wire.get("dictionary").is_none());
}

fn repeated(count: u64, index: u64) -> Value {
    json!({"repeat": count, "index": index})
}

fn with_rows(rows: Vec<Value>, dictionary: usize) -> Value {
    let mut wire = frame_json(&full_frame(2, &["aa", "aa"]));
    wire["rows"] = Value::Array(rows);
    let entry = wire["dictionary"][0].clone();
    wire["dictionary"] = Value::Array(vec![entry; dictionary]);
    wire
}

#[test]
fn repeat_references_are_checked() {
    assert!(decode(&with_rows(vec![repeated(1, 0)], 1)).is_ok());
    assert!(decode(&with_rows(vec![repeated(0, 0)], 1)).is_err());
    assert!(decode(&with_rows(vec![repeated(1, 1)], 1)).is_err());
    assert!(decode(&with_rows(vec![repeated(1, 1)], 2)).is_ok());
}

#[test]
fn the_row_count_bound_is_inclusive_and_sums_entries() {
    let bound = (MAX_HISTORY_LINES + usize::from(MAX_ROWS)) as u64;
    assert!(decode(&with_rows(vec![repeated(bound, 0)], 1)).is_ok());
    assert!(decode(&with_rows(vec![repeated(bound + 1, 0)], 1)).is_err());
    assert!(decode(&with_rows(
        vec![repeated(5000, 0), repeated(bound - 5000, 0)],
        1
    ))
    .is_ok());
    assert!(decode(&with_rows(
        vec![repeated(5000, 0), repeated(bound - 4999, 0)],
        1
    ))
    .is_err());
}

#[test]
fn the_dictionary_bound_is_inclusive() {
    let bound = MAX_HISTORY_LINES + usize::from(MAX_ROWS);
    assert!(decode(&with_rows(vec![repeated(1, 0)], bound)).is_ok());
    assert!(decode(&with_rows(vec![repeated(1, 0)], bound + 1)).is_err());
}

#[test]
fn missing_fields_are_named() {
    for field in [
        "session",
        "revision",
        "geometry",
        "alternate",
        "cursor",
        "palette",
        "history_rows",
        "available_history_rows",
        "history_limited",
        "origin",
        "rows",
    ] {
        let mut wire = frame_json(&full_frame(2, &["aa"]));
        wire.as_object_mut().unwrap().remove(field);
        let error = decode(&wire).unwrap_err().to_string();
        assert!(error.contains(field), "{field}: {error}");
    }
    let mut wire = frame_json(&full_frame(2, &["aa"]));
    wire["surprise"] = json!(1);
    assert!(decode(&wire).is_err());
}

#[test]
fn rows_and_frames_say_what_they_expect() {
    let error = serde_json::from_str::<Row>("1").unwrap_err().to_string();
    assert!(error.contains("bounded terminal row"), "{error}");
    let error = serde_json::from_str::<Frame>("1").unwrap_err().to_string();
    assert!(error.contains("bounded terminal frame"), "{error}");
}

fn run(repeat: u64, width: u8, text: &str) -> Value {
    json!({"repeat": repeat, "width": width, "text": text})
}

fn row_of(runs: Vec<Value>) -> Result<Row, serde_json::Error> {
    serde_json::from_value(json!({"cells": runs, "wrapped": false}))
}

#[test]
fn cell_runs_are_bounded_by_the_columns() {
    let columns = u64::from(MAX_COLUMNS);
    assert_eq!(row_of(vec![run(columns, 1, "a")]).unwrap().cells.len(), 512);
    assert!(row_of(vec![run(columns + 1, 1, "a")]).is_err());
    assert!(row_of(vec![run(1, 1, "a"), run(columns - 1, 1, "b")]).is_ok());
    assert!(row_of(vec![run(1, 1, "a"), run(columns, 1, "b")]).is_err());
    assert!(row_of(vec![run(0, 1, "a")]).is_err());
}

#[test]
fn cell_run_widths_and_symbols_must_agree() {
    assert!(row_of(vec![run(1, 2, "\u{3042}"), run(1, 0, "")]).is_ok());
    assert!(row_of(vec![run(1, 0, "a")]).is_err());
    assert!(row_of(vec![run(1, 1, "")]).is_err());
    assert!(row_of(vec![run(1, 3, "a")]).is_err());
}

#[test]
fn cell_run_text_is_bounded_in_bytes() {
    let symbol = "a".repeat(MAX_ROW_BYTES / 2);
    assert!(row_of(vec![run(2, 1, &symbol)]).is_ok());
    let over = "a".repeat(MAX_ROW_BYTES / 2 + 1);
    assert!(row_of(vec![run(2, 1, &over)]).is_err());
    // Earlier text counts against the same bound.
    assert!(row_of(vec![
        run(1, 1, "ab"),
        run(2, 1, &"a".repeat(MAX_ROW_BYTES / 2 - 1))
    ])
    .is_ok());
    assert!(row_of(vec![run(1, 1, "ab"), run(2, 1, &symbol)]).is_err());
}

#[test]
fn cell_runs_rebuild_the_text_and_ends() {
    let row = row_of(vec![run(2, 1, "a"), run(1, 2, "\u{3042}"), run(1, 0, "")]).unwrap();
    assert_eq!(row.text, "aa\u{3042}");
    let ends: Vec<u32> = row.cells.iter().map(|cell| cell.end).collect();
    assert_eq!(ends, [1, 2, 5, 5]);
}

#[test]
fn rows_drop_only_default_space_padding_on_the_wire() {
    let row = |cells: Vec<Cell>, text: &str| Row {
        text: text.into(),
        cells,
        wrapped: false,
    };
    let wire = |row: &Row| serde_json::to_value(row).unwrap()["cells"].clone();
    // Trailing default spaces are padding.
    assert_eq!(
        wire(&row(vec![cell(1, 1), cell(2, 1), cell(3, 1)], "a  ")),
        json!([run(1, 1, "a")])
    );
    // A final glyph that is not a space stays.
    assert_eq!(
        wire(&row(vec![cell(1, 1), cell(2, 1)], "ab")),
        json!([run(1, 1, "a"), run(1, 1, "b")])
    );
    // A styled space is content.
    let mut styled = cell(2, 1);
    styled.style.bold = true;
    let cells = wire(&row(vec![cell(1, 1), styled], "a "));
    assert_eq!(cells.as_array().unwrap().len(), 2);
    // Equal adjacent cells merge; different widths do not.
    assert_eq!(
        wire(&row(vec![cell(1, 1), cell(2, 1), cell(3, 1)], "aab")),
        json!([run(2, 1, "a"), run(1, 1, "b")])
    );
}

#[test]
fn an_update_decodes_a_valid_frame_and_refuses_an_invalid_one() {
    let update = Update {
        session: SessionId::new(1),
        phase: Phase::Running,
        frame: Some(Arc::new(full_frame(2, &["ab"]))),
        effects: vec![Effect::Bell],
        acknowledged_input: 4,
        warning: None,
    };
    let wire = serde_json::to_value(&update).unwrap();
    let decoded: Update = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(decoded.frame.unwrap().projection.to_string(), "ab\n");
    assert_eq!(decoded.acknowledged_input, 4);
    let mut broken = wire;
    broken["frame"]["geometry"]["columns"] = json!(0);
    assert!(serde_json::from_value::<Update>(broken).is_err());
}

#[test]
fn the_capacity_limits_are_pinned() {
    assert_eq!(MAX_INPUT_BYTES, 1_048_576);
    assert_eq!(MAX_HISTORY_BYTES, 16_777_216);
    assert_eq!(MAX_PROJECTION_BYTES, 16_777_216);
    assert_eq!(MAX_ROW_BYTES, 65_536);
}

#[test]
fn a_leading_continuation_cell_does_not_underflow_the_byte_lookup() {
    let row = Row {
        text: "a".into(),
        cells: vec![cell(0, 0), cell(1, 1)],
        wrapped: false,
    };
    assert_eq!(row.byte_at(0), 0);
}

#[test]
fn the_row_storage_budget_includes_spare_capacity_and_is_inclusive() {
    use crate::projection::{cost, ROW_STORAGE_LIMIT};

    let mut frame = full_frame(1, &["a", "b"]);
    let first = cost(&frame.rows[0].row);
    let row = Arc::make_mut(&mut frame.rows[1].row);
    let spare = ROW_STORAGE_LIMIT - first - cost(row);
    row.text.reserve_exact(spare);
    assert_eq!(first + cost(row), ROW_STORAGE_LIMIT);
    frame.validate().unwrap();
    let row = Arc::make_mut(&mut frame.rows[1].row);
    row.text.reserve_exact(spare + 1);
    assert!(matches!(
        frame.validate(),
        Err(crate::Error::Capacity("terminal row storage"))
    ));
}
