use super::{count, MAX_EDITS};
use ropey::Rope;
use std::cell::Cell;

#[test]
fn counts_real_lines_with_their_terminators_in_both_directions() {
    for (before, after, added, removed) in [
        ("", "", 0, 0),
        ("", "\n", 1, 0),
        ("", "one\n\nthree", 3, 0),
        ("one", "one\n", 1, 1),
        ("one\r\n", "one\n", 1, 1),
        ("one\n", "one\n\n", 1, 0),
        ("a\nb\nc\n", "b\nc\na\n", 1, 1),
        ("a\nb\nc\nd\n", "a\nβ\nc\nnew\nd\n", 2, 1),
    ] {
        let source = Rope::from_str(before);
        let draft = Rope::from_str(after);
        assert_eq!(count(&source, &draft, || false), Some((added, removed)));
        assert_eq!(count(&draft, &source, || false), Some((removed, added)));
    }
}

// Independent oracle: try either skip at every mismatch on tiny inputs.
fn common(a: &[&str], b: &[&str]) -> usize {
    match (a, b) {
        ([x, xs @ ..], [y, ys @ ..]) if x == y => 1 + common(xs, ys),
        ([_, xs @ ..], [_, ys @ ..]) => common(xs, b).max(common(a, ys)),
        _ => 0,
    }
}

#[test]
fn agrees_with_longest_common_subsequence_for_every_pair_up_to_five_lines() {
    let mut texts = vec![String::new()];
    for _ in 0..5 {
        texts = std::iter::once(String::new())
            .chain(
                texts
                    .into_iter()
                    .flat_map(|s| [format!("{s}a\n"), format!("{s}b\n")]),
            )
            .collect();
    }
    let cases: Vec<_> = texts
        .iter()
        .map(|s| {
            (
                Rope::from_str(s),
                s.split_inclusive('\n').collect::<Vec<_>>(),
            )
        })
        .collect();
    for (source, a) in &cases {
        for (draft, b) in &cases {
            let kept = common(a, b);
            assert_eq!(
                count(source, draft, || false),
                Some((b.len() - kept, a.len() - kept)),
                "{a:?} -> {b:?}"
            );
        }
    }
}

#[test]
fn a_shift_of_repeated_lines_is_one_insertion_and_one_removal() {
    let source = Rope::from_str(&"a\nb\n".repeat(2_048));
    let draft = Rope::from_str(&"b\na\n".repeat(2_048));
    assert_eq!(count(&source, &draft, || false), Some((1, 1)));
}

#[test]
fn a_large_insertion_between_common_edges_needs_no_search() {
    let source = Rope::from_str("start\nend");
    let added = MAX_EDITS + 1;
    let draft = Rope::from_str(&format!("start\n{}end", "inserted\n".repeat(added)));
    assert_eq!(count(&source, &draft, || false), Some((added, 0)));
}

#[test]
fn cancellation_stops_even_an_empty_diff_or_a_long_equal_run() {
    let empty = Rope::new();
    assert_eq!(count(&empty, &empty, || true), None);
    let source = Rope::from_str(&"same\n".repeat(1_000));
    let polls = Cell::new(0);
    assert_eq!(
        count(&source, &source, || {
            polls.set(polls.get() + 1);
            polls.get() >= 20
        }),
        None
    );
}

#[test]
fn over_budget_is_unavailable_not_a_partial_count() {
    let source = Rope::from_str("source\n");
    let draft = Rope::from_str(&"draft\n".repeat(MAX_EDITS + 2));
    assert_eq!(count(&source, &draft, || false), None);

    // Well within the edit cap, but repeated long-line comparisons would
    // exceed the byte budget even though the inputs themselves are small.
    let source = Rope::from_str(&format!("{}\n", "a".repeat(4_096)).repeat(100));
    let draft = Rope::from_str(&format!("{}\n", "b".repeat(4_096)).repeat(100));
    assert_eq!(count(&source, &draft, || false), None);
}
