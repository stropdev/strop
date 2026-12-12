use super::*;
use crate::{FrozenLine, RequestKind};
use serde_json::json;
use strop_core::id::{Arena, BufferRevision, DocumentKind, LineIndex};

fn request(text: &str, caret: usize) -> RequestInput {
    let mut documents: Arena<DocumentKind, ()> = Arena::default();
    RequestInput {
        document: documents.try_insert(()).unwrap(),
        revision: BufferRevision::new(0),
        path: "/fixture/source.rs".into(),
        line: LineIndex::new(0),
        byte_col: ByteColumn::new(caret),
        line_text: FrozenLine::from(text),
        kind: RequestKind::Hover,
        rename_to: None,
        rename_files: None,
    }
}

fn edit_item(label: &str, line: u32, column: u32) -> CompletionItem {
    serde_json::from_value(json!({
        "label": label,
        "textEdit": {
            "range": {
                "start": {"line": line, "character": column},
                "end": {"line": line, "character": column + 1}
            },
            "newText": label
        }
    }))
    .unwrap()
}

fn filter_of<'a>(
    input: &'a RequestInput,
    start: usize,
    server_caret: usize,
    encoding: PositionEncoding,
) -> CompletionFilter<'a> {
    CompletionFilter::new(
        input,
        ByteColumn::new(start),
        ServerColumn::new(server_caret),
        encoding,
    )
    .unwrap()
}

#[test]
fn an_edit_start_selects_the_prefix_to_match() {
    let input = request("foo.bar", 7);
    let filter = filter_of(&input, 4, 7, PositionEncoding::Utf8);
    assert_eq!(filter.matches(&edit_item("bar", 0, 4)), Ok(true));
    assert_eq!(filter.matches(&edit_item("baz", 0, 4)), Ok(false));
    // A start further left widens the prefix.
    assert_eq!(filter.matches(&edit_item("foo.bar", 0, 0)), Ok(true));
    assert_eq!(filter.matches(&edit_item("bar", 0, 0)), Ok(false));
    // Without an edit the request's own prefix start is used.
    let plain: CompletionItem = serde_json::from_value(json!({"label": "bar"})).unwrap();
    assert_eq!(filter.matches(&plain), Ok(true));
}

#[test]
fn insert_and_replace_edits_filter_from_the_replace_range() {
    let input = request("foo.bar", 7);
    let filter = filter_of(&input, 4, 7, PositionEncoding::Utf8);
    let range = |start: u32| json!({"start": {"line": 0, "character": start}, "end": {"line": 0, "character": 7}});
    let item: CompletionItem = serde_json::from_value(json!({
        "label": "foo.bar",
        "textEdit": {"insert": range(4), "replace": range(0), "newText": "foo.bar"}
    }))
    .unwrap();
    // The replace range starts at 0, the insert range at 4.
    assert_eq!(filter.matches(&item), Ok(true));
}

#[test]
fn an_edit_on_another_line_is_refused() {
    let input = request("foo.bar", 7);
    let filter = filter_of(&input, 4, 7, PositionEncoding::Utf8);
    assert_eq!(
        filter.matches(&edit_item("bar", 1, 4)),
        Err(CompletionDecodeError::FilterPosition)
    );
}

#[test]
fn an_edit_start_right_of_the_caret_is_refused() {
    let input = request("foo.bar", 7);
    let filter = filter_of(&input, 4, 7, PositionEncoding::Utf8);
    assert_eq!(
        filter.matches(&edit_item("x", 0, 8)),
        Err(CompletionDecodeError::FilterPosition)
    );
    // Starting exactly at the caret is an empty prefix.
    assert_eq!(filter.matches(&edit_item("x", 0, 7)), Ok(true));
}

#[test]
fn utf8_edit_starts_are_bounded_and_on_boundaries() {
    let text = "a".repeat(1100);
    let input = request(&text, 1100);
    let filter = filter_of(&input, 1090, 1100, PositionEncoding::Utf8);
    assert!(filter.matches(&edit_item("a", 0, 76)).is_ok());
    assert_eq!(
        filter.matches(&edit_item("a", 0, 75)),
        Err(CompletionDecodeError::FilterPosition)
    );
    let input = request("a\u{e9}b", 4);
    let filter = filter_of(&input, 3, 4, PositionEncoding::Utf8);
    // Column 2 splits the two-byte character.
    assert_eq!(
        filter.matches(&edit_item("b", 0, 2)),
        Err(CompletionDecodeError::FilterPosition)
    );
    assert_eq!(filter.matches(&edit_item("\u{e9}b", 0, 1)), Ok(true));
}

#[test]
fn utf16_edit_starts_are_bounded_and_never_split_a_pair() {
    let text = "\u{e9}".repeat(600);
    let input = request(&text, 1200);
    let filter = filter_of(&input, 1196, 600, PositionEncoding::Utf16);
    assert!(filter.matches(&edit_item("\u{e9}", 0, 88)).is_ok());
    assert_eq!(
        filter.matches(&edit_item("\u{e9}", 0, 87)),
        Err(CompletionDecodeError::FilterPosition)
    );
    let input = request("a\u{1f600}", 5);
    let filter = filter_of(&input, 5, 3, PositionEncoding::Utf16);
    assert!(filter.matches(&edit_item("x", 0, 1)).is_ok());
    assert_eq!(
        filter.matches(&edit_item("x", 0, 2)),
        Err(CompletionDecodeError::FilterPosition)
    );
    // Further left than the line begins.
    assert!(filter.matches(&edit_item("x", 0, 0)).is_ok());
}

#[test]
fn a_filter_needs_a_prefix_start_inside_the_line_before_the_caret() {
    let new = |text: &str, caret: usize, start: usize| {
        CompletionFilter::new(
            &request(text, caret),
            ByteColumn::new(start),
            ServerColumn::new(caret),
            PositionEncoding::Utf8,
        )
        .map(|_| ())
    };
    assert!(new("abc", 3, 0).is_ok());
    assert!(new("abc", 3, 3).is_ok());
    assert!(new("abc", 3, 4).is_err());
    assert!(new("abc", 2, 3).is_err());
    assert!(new("a\u{e9}", 2, 0).is_err());
    assert!(new("a\u{e9}", 3, 2).is_err());
    let long = "a".repeat(2000);
    assert!(new(&long, 1500, 1500 - MAX_FILTER_BYTES).is_ok());
    assert!(new(&long, 1500, 1500 - MAX_FILTER_BYTES - 1).is_err());
}
