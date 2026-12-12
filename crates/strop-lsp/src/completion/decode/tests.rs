use super::*;
use crate::{PositionEncoding, ServerColumn};
use serde_json::json;
use strop_core::id::ByteColumn;

fn decode(value: Value) -> Result<CompletionList, Error> {
    decode_with(value, || false)
}

fn decode_with(value: Value, cancelled: impl FnMut() -> bool) -> Result<CompletionList, Error> {
    let request = super::super::tests::input("", 0);
    let filter = CompletionFilter::new(
        &request,
        ByteColumn::new(0),
        ServerColumn::new(0),
        PositionEncoding::Utf8,
    )
    .unwrap();
    decode_list(value, &filter, cancelled)
}

/// An item whose footprint is exactly `bytes` (keys and string values).
fn item_of_bytes(label: &str, bytes: usize) -> Value {
    // "label" + label + "data" + the data string.
    let used = "label".len() + label.len() + "data".len();
    json!({"label": label, "data": "x".repeat(bytes - used)})
}

/// An item whose footprint is exactly `nodes` JSON nodes.
fn item_of_nodes(label: &str, nodes: usize) -> Value {
    // the object, the label string, the data array, then its elements.
    json!({"label": label, "data": vec![0; nodes - 3]})
}

fn footprint_of(value: &Value) -> Result<Footprint, Error> {
    let mut size = Footprint::default();
    footprint(value, 0, &mut size).map(|()| size)
}

#[test]
fn an_items_footprint_counts_nodes_and_bytes() {
    let size = footprint_of(&json!({"label": "ab", "data": [1, "xyz"]})).unwrap();
    // object, "ab", array, 1, "xyz"
    assert_eq!(size.nodes, 5);
    // "label" + "ab" + "data" + "xyz"
    assert_eq!(size.bytes, 5 + 2 + 4 + 3);
}

#[test]
fn an_item_at_the_byte_limit_is_kept_and_one_over_is_omitted() {
    let at = item_of_bytes("a", MAX_COMPLETION_ITEM_BYTES);
    assert!(footprint_of(&at).is_ok());
    let result = decode(json!([at])).unwrap();
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.omitted_oversized, 0);
    assert!(!result.client_truncated);

    let over = item_of_bytes("a", MAX_COMPLETION_ITEM_BYTES + 1);
    assert_eq!(footprint_of(&over).err(), Some(Error::ItemLimit));
    let result = decode(json!([over])).unwrap();
    assert!(result.items.is_empty());
    assert_eq!(result.omitted_oversized, 1);
    assert!(result.client_truncated);
}

#[test]
fn a_key_that_reaches_the_byte_limit_is_checked_before_its_value() {
    let key = "k".repeat(MAX_COMPLETION_ITEM_BYTES - "label".len() - 1);
    let mut item = serde_json::Map::new();
    item.insert("label".into(), json!("a"));
    item.insert(key, json!(0));
    assert!(footprint_of(&Value::Object(item.clone())).is_ok());
    item.insert("zz".into(), json!(0));
    assert_eq!(
        footprint_of(&Value::Object(item)).err(),
        Some(Error::ItemLimit)
    );
}

#[test]
fn an_item_at_the_node_limit_is_kept_and_one_over_is_omitted() {
    let at = item_of_nodes("a", MAX_COMPLETION_ITEM_NODES);
    assert_eq!(footprint_of(&at).unwrap().nodes, MAX_COMPLETION_ITEM_NODES);
    assert_eq!(decode(json!([at])).unwrap().items.len(), 1);
    let over = item_of_nodes("a", MAX_COMPLETION_ITEM_NODES + 1);
    assert_eq!(footprint_of(&over).err(), Some(Error::ItemLimit));
    assert_eq!(decode(json!([over])).unwrap().omitted_oversized, 1);
}

fn nested_arrays(levels: usize) -> Value {
    (0..levels).fold(json!([]), |inner, _| json!([inner]))
}

fn nested_objects(levels: usize) -> Value {
    (0..levels).fold(json!({}), |inner, _| json!({"k": inner}))
}

#[test]
fn nesting_is_bounded_at_sixty_four_levels() {
    // The item object is depth 0 and its data value depth 1, so a value
    // nested 63 levels deep reaches depth 64, the last one allowed.
    for (name, build) in [
        ("arrays", nested_arrays as fn(usize) -> Value),
        ("objects", nested_objects),
    ] {
        let fits = json!({"label": "a", "data": build(63)});
        assert!(footprint_of(&fits).is_ok(), "{name} at the limit");
        let over = json!({"label": "a", "data": build(64)});
        assert_eq!(
            footprint_of(&over).err(),
            Some(Error::ItemLimit),
            "{name} over"
        );
    }
}

#[test]
fn the_list_byte_budget_keeps_what_fits_and_reports_truncation() {
    let each = MAX_COMPLETION_ITEM_BYTES;
    let fit = MAX_COMPLETION_BYTES / each;
    assert_eq!(fit * each, MAX_COMPLETION_BYTES);
    let items: Vec<Value> = (0..fit + 1)
        .map(|n| item_of_bytes(&format!("{}", n % 10), each))
        .collect();
    // Exactly the budget: all kept, nothing truncated.
    let result = decode(json!(items[..fit])).unwrap();
    assert_eq!(result.items.len(), fit);
    assert!(!result.client_truncated);
    // One more cannot fit.
    let result = decode(json!(items)).unwrap();
    assert_eq!(result.items.len(), fit);
    assert!(result.client_truncated);
}

#[test]
fn the_list_node_budget_keeps_what_fits_and_reports_truncation() {
    let each = MAX_COMPLETION_ITEM_NODES;
    let fit = MAX_COMPLETION_NODES / each;
    assert_eq!(fit * each, MAX_COMPLETION_NODES);
    let items: Vec<Value> = (0..fit + 1)
        .map(|n| item_of_nodes(&format!("{}", n % 10), each))
        .collect();
    let result = decode(json!(items[..fit])).unwrap();
    assert_eq!(result.items.len(), fit);
    assert!(!result.client_truncated);
    let result = decode(json!(items)).unwrap();
    assert_eq!(result.items.len(), fit);
    assert!(result.client_truncated);
}

#[test]
fn a_late_small_item_still_fits_when_a_big_one_did_not() {
    let each = MAX_COMPLETION_ITEM_BYTES;
    let fit = MAX_COMPLETION_BYTES / each;
    let mut items: Vec<Value> = (0..fit).map(|_| item_of_bytes("a", each)).collect();
    items.push(json!({"label": "b"}));
    let result = decode(json!(items)).unwrap();
    // The budget is spent: the small item is dropped too, and says so.
    assert_eq!(result.items.len(), fit);
    assert!(result.client_truncated);
}

#[test]
fn the_window_holds_exactly_the_item_limit() {
    let items = |count: usize| -> Value {
        json!((0..count)
            .map(|n| json!({"label": format!("i{n:04}")}))
            .collect::<Vec<_>>())
    };
    let result = decode(items(MAX_COMPLETION_ITEMS)).unwrap();
    assert_eq!(result.items.len(), MAX_COMPLETION_ITEMS);
    assert!(!result.client_truncated);
    let result = decode(items(MAX_COMPLETION_ITEMS + 1)).unwrap();
    assert_eq!(result.items.len(), MAX_COMPLETION_ITEMS);
    assert!(result.client_truncated);
    // The earliest ordinals win ties on sort text.
    let ordinals: Vec<u32> = result.items.iter().map(|entry| entry.ordinal).collect();
    assert_eq!(
        ordinals,
        (0..MAX_COMPLETION_ITEMS as u32).collect::<Vec<_>>()
    );
}

#[test]
fn oversized_items_are_counted_even_when_nothing_else_is_truncated() {
    let over = item_of_bytes("a", MAX_COMPLETION_ITEM_BYTES + 1);
    let result = decode(json!([over.clone(), {"label": "ok"}, over])).unwrap();
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.items[0].ordinal, 1);
    assert_eq!(result.omitted_oversized, 2);
    assert!(result.client_truncated);
}

#[test]
fn cancellation_is_polled_at_the_start_and_every_thirty_two_items() {
    let items: Vec<Value> = (0..70).map(|n| json!({"label": format!("i{n}")})).collect();
    let mut polls = 0;
    decode_with(json!(items), || {
        polls += 1;
        false
    })
    .unwrap();
    // once up front, then ordinals 0, 32 and 64.
    assert_eq!(polls, 4);
    let mut polls = 0;
    let cancelled = decode_with(json!(items), || {
        polls += 1;
        polls == 3
    });
    assert_eq!(cancelled, Err(Error::Cancelled));
    assert_eq!(polls, 3);
}

#[test]
fn item_defaults_are_refused_unless_empty() {
    let list =
        |defaults: Value| json!({"isIncomplete": false, "items": [], "itemDefaults": defaults});
    assert!(decode(list(Value::Null)).is_ok());
    assert!(decode(list(json!({}))).is_ok());
    assert_eq!(decode(list(json!({"x": 1}))), Err(Error::ListDefaults));
    assert_eq!(decode(list(json!(5))), Err(Error::ListDefaults));
}

#[test]
fn a_list_object_needs_its_flag_and_items() {
    assert_eq!(decode(json!({"items": []})), Err(Error::List));
    assert_eq!(decode(json!({"isIncomplete": true})), Err(Error::List));
    assert_eq!(
        decode(json!({"isIncomplete": true, "items": 3})),
        Err(Error::List)
    );
    assert_eq!(decode(json!("text")), Err(Error::List));
    let incomplete = decode(json!({"isIncomplete": true, "items": []})).unwrap();
    assert!(incomplete.server_incomplete);
    assert!(!incomplete.client_truncated);
}

fn ranked(label: &str, sort: Option<&str>, ordinal: usize) -> RankedItem {
    let mut value = json!({"label": label});
    if let Some(sort) = sort {
        value["sortText"] = json!(sort);
    }
    let (item, footprint) = item(value).unwrap();
    RankedItem {
        ordinal,
        item,
        footprint,
    }
}

#[test]
fn ranked_items_compare_by_sort_text_then_ordinal() {
    let a = ranked("a", None, 1);
    let same = ranked("zzz", Some("a"), 1);
    assert!(a == same);
    assert!(a != ranked("a", None, 2));
    assert!(a != ranked("b", None, 1));
    assert!(ranked("a", None, 1) < ranked("a", None, 2));
    assert!(ranked("a", None, 2) < ranked("b", None, 1));
    assert_eq!(a.partial_cmp(&same), Some(Ordering::Equal));
}

fn original() -> CompletionItem {
    deserialize_item(json!({
        "label": "run",
        "insertText": "run()",
        "insertTextFormat": 2,
        "insertTextMode": 2,
        "textEdit": {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "newText": "run()"},
        "command": {"title": "t", "command": "c"}
    }))
    .unwrap()
}

fn resolved(extra: Value) -> Result<(), Error> {
    let mut base = json!({"label": "run"});
    for (key, value) in extra.as_object().unwrap() {
        base[key] = value.clone();
    }
    decode_resolved(base, &original()).map(|_| ())
}

#[test]
fn resolve_may_add_documentation_but_not_change_the_operation() {
    assert_eq!(
        resolved(json!({"documentation": "docs", "detail": "d"})),
        Ok(())
    );
    assert_eq!(resolved(json!({})), Ok(()));
    // Repeating the same operation is allowed.
    assert_eq!(resolved(json!({"insertText": "run()"})), Ok(()));
    assert_eq!(resolved(json!({"insertTextFormat": 2})), Ok(()));
    assert_eq!(resolved(json!({"insertTextMode": 2})), Ok(()));
    assert_eq!(
        resolved(json!({"command": {"title": "t", "command": "c"}})),
        Ok(())
    );
    assert_eq!(
        resolved(
            json!({"textEdit": {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "newText": "run()"}})
        ),
        Ok(())
    );
    // Changing any one of them is refused.
    let changed = Err(Error::ResolveChangedOperation);
    assert_eq!(resolved(json!({"insertText": "other"})), changed);
    assert_eq!(resolved(json!({"insertTextFormat": 1})), changed);
    assert_eq!(resolved(json!({"insertTextMode": 1})), changed);
    assert_eq!(
        resolved(json!({"command": {"title": "t", "command": "x"}})),
        changed
    );
    assert_eq!(
        resolved(
            json!({"textEdit": {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 2}}, "newText": "run()"}})
        ),
        changed
    );
    assert_eq!(
        decode_resolved(json!({"label": "other"}), &original()),
        Err(Error::ResolveChangedOperation)
    );
}

#[test]
fn resolve_compares_empty_insert_text_as_the_label() {
    let plain = deserialize_item(json!({"label": "run"})).unwrap();
    // Neither says anything: both mean the label.
    assert!(decode_resolved(json!({"label": "run", "insertText": ""}), &plain).is_ok());
    assert!(decode_resolved(json!({"label": "run", "insertText": "run"}), &plain).is_ok());
    assert_eq!(
        decode_resolved(json!({"label": "run", "insertText": "x"}), &plain),
        Err(Error::ResolveChangedOperation)
    );
    let empty = deserialize_item(json!({"label": "run", "insertText": ""})).unwrap();
    assert!(decode_resolved(json!({"label": "run", "insertText": "run"}), &empty).is_ok());
    // Defaults: plain-text format and as-is mode.
    assert!(decode_resolved(json!({"label": "run", "insertTextFormat": 1}), &plain).is_ok());
    assert!(decode_resolved(json!({"label": "run", "insertTextMode": 1}), &plain).is_ok());
    assert_eq!(
        decode_resolved(json!({"label": "run", "insertTextFormat": 2}), &plain),
        Err(Error::ResolveChangedOperation)
    );
    assert_eq!(
        decode_resolved(json!({"label": "run", "insertTextMode": 2}), &plain),
        Err(Error::ResolveChangedOperation)
    );
}
