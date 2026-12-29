//! Marks through a batch (0108 D1.10): every edit of a batch is judged in
//! the coordinates it addressed, so a batch decides like the same edits made
//! one by one.

use crate::editor::Editor;
use strop_core::{Buffer, Range, Replacement};

fn batch(e: &mut Editor, edits: &[(usize, usize, &str)]) {
    let document = e.current();
    let base = e.buf().revision();
    let edits = edits
        .iter()
        .map(|&(start, end, text)| Replacement::new(Range::charwise(start, end), text.to_string()))
        .collect();
    e.apply(document, base, edits, false).unwrap();
}

#[test]
fn a_mark_goes_with_its_line_in_any_edit_of_a_batch() {
    let mut e = Editor::new(Buffer::from_text("aa\nbb\ncc\n"));
    let document = e.current();
    // 'a' on "cc", 'b' on "bb"
    e.editing.places.marks.insert('a', (document, 6));
    e.editing.places.marks.insert('b', (document, 3));
    // delete the first and the last line in one batch
    batch(&mut e, &[(0, 3, ""), (6, 9, "")]);
    assert_eq!(e.buf().text().to_string(), "bb\n");
    assert_eq!(
        e.editing.places.marks.get(&'a'),
        None,
        "the mark's line was deleted"
    );
    assert_eq!(e.editing.places.marks.get(&'b'), Some(&(document, 0)));
}

#[test]
fn a_join_in_a_batch_keeps_the_mark_on_the_joined_line() {
    let mut e = Editor::new(Buffer::from_text("aa\nbb\ncc\n"));
    let document = e.current();
    // on the newline ending "bb"
    e.editing.places.marks.insert('a', (document, 5));
    // delete the first line, and join "bb" with "cc" (a mid-line start)
    batch(&mut e, &[(0, 3, ""), (5, 6, "")]);
    assert_eq!(e.buf().text().to_string(), "bbcc\n");
    assert_eq!(e.editing.places.marks.get(&'a'), Some(&(document, 2)));
}

/// `HIST-6`: a step closes when its body returns, however it returns: an early return inside
/// it leaves no open group, and the edits it made undo as one unit.
#[test]
fn an_early_return_inside_a_step_still_closes_it() {
    let mut e = Editor::new(Buffer::from_text("abc\n"));
    let document = e.current();
    let outcome: Result<(), &str> = e.step(document, |e, step| {
        let _ = step;
        let base = e.doc(document).buf().revision();
        e.apply(
            document,
            base,
            vec![Replacement::new(Range::charwise(0, 0), "x")],
            true,
        )
        .unwrap();
        let base = e.doc(document).buf().revision();
        e.apply(
            document,
            base,
            vec![Replacement::new(Range::charwise(1, 1), "y")],
            true,
        )
        .unwrap();
        Err("stop here")
    });
    assert!(outcome.is_err());
    assert!(
        !e.doc(document).buf().history().open(),
        "the group is closed"
    );
    assert_eq!(e.doc(document).buf().text().to_string(), "xyabc\n");
    e.doc_mut(document).test_buf_mut().undo().unwrap();
    assert_eq!(
        e.doc(document).buf().text().to_string(),
        "abc\n",
        "both edits undo as one unit"
    );
}

/// `EDIT-3`, the holders' half: a refused change moves no mark and records nothing.
#[test]
fn a_refused_change_moves_no_holder_and_records_nothing() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
    let document = e.current();
    e.editing.places.marks.insert('a', (document, 9));
    let base = e.buf().revision();
    let (text, depth) = (e.buf().text().to_string(), e.buf().history().depth());
    let stale = strop_core::id::BufferRevision::new(base.get() + 1);
    let result = e.apply(
        document,
        stale,
        vec![Replacement::new(Range::charwise(0, 0), "new\n")],
        false,
    );
    assert!(result.is_err(), "a stale base is refused");
    assert_eq!(
        e.editing.places.marks[&'a'],
        (document, 9),
        "the mark did not move"
    );
    assert_eq!(e.buf().text().to_string(), text);
    assert_eq!(e.buf().revision(), base);
    assert_eq!(e.buf().history().depth(), depth);
    assert!(!e.buf().is_dirty());
}

/// `EDIT-10`: when `apply` returns, the holders are already at the new revision.
#[test]
fn a_holder_is_moved_by_the_time_apply_returns() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
    e.editing.places.marks.insert('a', (e.current(), 9));
    batch(&mut e, &[(0, 0, "new\n")]);
    assert_eq!(
        e.editing.places.marks[&'a'].1, 13,
        "moved with the inserted line, before anything else ran"
    );
}

/// `HIST-7`, as the code guarantees it today: an undo step belongs to one document's history,
/// so an edit of another document made inside it is recorded in that other document's own
/// history, and closing the step does not touch it.
#[test]
fn a_step_belongs_to_its_document_and_another_documents_edit_is_recorded_there() {
    let mut e = Editor::new(Buffer::from_text("first\n"));
    let first = e.current();
    let second = e
        .world
        .docs
        .try_insert(crate::editor::Document::new(Buffer::from_text("second\n")))
        .unwrap();
    let depths = |e: &Editor| {
        (
            e.doc(first).buf().history().depth(),
            e.doc(second).buf().history().depth(),
        )
    };
    let (first_before, second_before) = depths(&e);
    e.step(first, |e, _step| {
        let base = e.doc(second).buf().revision();
        e.apply(
            second,
            base,
            vec![Replacement::new(Range::charwise(0, 0), "x")],
            false,
        )
        .unwrap();
    });
    let (first_after, second_after) = depths(&e);
    assert_eq!(
        first_after, first_before,
        "the step's document recorded nothing"
    );
    assert_eq!(
        second_after,
        second_before + 1,
        "the edit is in its own history"
    );
    e.doc_mut(second).test_buf_mut().undo().unwrap();
    assert_eq!(e.doc(second).buf().text().to_string(), "second\n");
}

/// Whether any revision of `document` kept the selections it began from.
fn kept_selections(e: &Editor, document: strop_core::id::DocumentId) -> bool {
    let history = e.doc(document).buf().history();
    (1..=history.depth() + 1).any(|revision| history.selections(revision).is_some())
}

/// One edit as one step, the cursors planted or merged by `prepare` before
/// it opens and by `during` after the edit.
fn stepped_edit(e: &mut Editor, prepare: impl Fn(&mut Editor), during: impl Fn(&mut Editor)) {
    prepare(e);
    let document = e.current();
    e.step(document, |e, _| {
        batch(e, &[(0, 0, "x")]);
        during(e);
    });
}

#[test]
fn a_step_keeps_its_selections_only_when_it_began_or_ended_with_several() {
    let none = |_: &mut Editor| {};
    let plant = |e: &mut Editor| e.sels_mut().plant_extra(2);
    let merge = |e: &mut Editor| e.sels_mut().set_extras([]);
    type Cursors<'a> = &'a dyn Fn(&mut Editor);
    let cases: [(&str, Cursors, Cursors, bool); 4] = [
        ("one before, one after", &none, &none, false),
        ("one before, two after", &none, &plant, true),
        ("two before, one after", &plant, &merge, true),
        ("two before, two after", &plant, &none, true),
    ];
    for (name, prepare, during, kept) in cases {
        let mut e = Editor::new(Buffer::from_text("aaaa\n"));
        let document = e.current();
        stepped_edit(&mut e, prepare, during);
        assert_eq!(kept_selections(&e, document), kept, "{name}");
    }
}

#[test]
fn a_joined_step_leaves_the_selections_to_the_outermost() {
    let mut e = Editor::new(Buffer::from_text("aaaa\n"));
    let document = e.current();
    e.step(document, |e, _| {
        e.step(document, |e, _| {
            batch(e, &[(0, 0, "x")]);
            e.sels_mut().plant_extra(3);
        });
        assert!(
            !kept_selections(e, document),
            "the inner close committed nothing"
        );
    });
    assert!(
        kept_selections(&e, document),
        "the outermost close keeps them"
    );
}

#[test]
fn a_step_of_another_document_keeps_no_selections_of_this_one() {
    let mut e = Editor::new(Buffer::from_text("first\n"));
    let second = e
        .world
        .docs
        .try_insert(crate::editor::Document::new(Buffer::from_text("second\n")))
        .unwrap();
    e.sels_mut().plant_extra(2);
    e.step(second, |e, _| {
        let base = e.doc(second).buf().revision();
        e.apply(
            second,
            base,
            vec![Replacement::new(Range::charwise(0, 0), "y")],
            false,
        )
        .unwrap();
    });
    assert!(!kept_selections(&e, second));
}

#[test]
fn the_mark_listing_shows_each_mark_line_and_text_name_sorted() {
    let mut e = Editor::new(Buffer::from_text("  alpha  \nbeta\ngamma\n"));
    let document = e.current();
    e.editing.places.marks.insert('b', (document, 10));
    e.editing.places.marks.insert('a', (document, 3));
    let long = "z".repeat(60);
    e.editing.places.marks.insert('c', (document, 0));
    assert_eq!(
        e.mark_rows(),
        vec![
            ('a', 1, "alpha".to_string()),
            ('b', 2, "beta".to_string()),
            ('c', 1, "alpha".to_string()),
        ]
    );
    e.sels_mut().set_head(0);
    batch(&mut e, &[(0, 9, long.as_str())]);
    let rows = e.mark_rows();
    assert_eq!(rows[0].2.chars().count(), 48, "the text is cut at 48");
}

/// `HIST-7`, the type half: a batch names the open step of the document it changes
/// (`Origin::User(&Step)`, `Origin::Service(&Step)`); another document's step is refused as
/// `TransactError::Step` and nothing changes.
#[test]
fn an_edit_naming_another_documents_step_is_refused() {
    use crate::editor::transact::{Change, Origin, TransactError};
    let mut e = Editor::new(Buffer::from_text("first\n"));
    let first = e.current();
    let second = e
        .world
        .docs
        .try_insert(crate::editor::Document::new(Buffer::from_text("second\n")))
        .unwrap();
    let base = e.doc(first).buf().revision();
    let change = || Change::Batch {
        edits: vec![Replacement::new(Range::charwise(0, 0), "x")],
        undo_open: false,
        intent: crate::editor::transact::EditIntent::Plain,
    };
    e.step(second, |e, step| {
        for origin in [Origin::User(step), Origin::Service(step)] {
            assert_eq!(
                e.transact(first, base, change(), origin),
                Err(TransactError::Step)
            );
        }
    });
    assert_eq!(e.doc(first).buf().text().to_string(), "first\n");
    assert_eq!(e.doc(first).buf().revision(), base);
}

#[test]
fn a_committed_change_carries_the_journal_it_published() {
    use crate::editor::transact::{Change, Origin, Travel};
    let mut e = Editor::new(Buffer::from_text("abc\n"));
    let document = e.current();
    let base = e.buf().revision();
    let edits = vec![
        Replacement::new(Range::charwise(0, 1), "XY"),
        Replacement::new(Range::charwise(3, 3), "!"),
    ];
    let committed = e.apply(document, base, edits, false).unwrap();
    // one entry per replacement, back to front, in pre-edit geometry
    let extents: Vec<_> = committed.changes.iter().map(|c| c.extent()).collect();
    assert_eq!(extents, vec![(3, 3, 4), (0, 1, 2)]);
    assert_eq!(
        committed.changes.last().unwrap().revision,
        committed.revision
    );
    // an empty batch publishes nothing
    let base = e.buf().revision();
    let empty = e.apply(document, base, vec![], false).unwrap();
    assert!(empty.changes.is_empty());
    // a history move carries what it replayed
    let base = e.buf().revision();
    let undone = e
        .transact(
            document,
            base,
            Change::Travel(Travel::Undo),
            Origin::History,
        )
        .unwrap();
    assert!(!undone.changes.is_empty());
    assert_eq!(e.buf().text().to_string(), "abc\n");
    // the buffer's own journal was taken: nothing is left to read twice
    assert!(e.doc(document).buf().changes().is_empty());
}

#[test]
fn stale_snapshot_and_travel_report_expected_base_and_found_current() {
    use crate::editor::transact::{Change, Origin, TransactError, Travel};
    let mut e = Editor::new(Buffer::from_text("abc\n"));
    let document = e.current();
    let stale_base = e.buf().revision();
    e.apply(
        document,
        stale_base,
        vec![Replacement::new(Range::charwise(0, 1), "X")],
        false,
    )
    .unwrap();
    let current = e.buf().revision();
    assert_ne!(stale_base, current);

    let snapshot_err = e
        .transact(
            document,
            stale_base,
            Change::Snapshot {
                text: ropey::Rope::from_str("replaced\n"),
                map: strop_core::SnapshotMap::SameLine,
            },
            Origin::Reload,
        )
        .unwrap_err();
    assert_eq!(
        snapshot_err,
        TransactError::Edit(strop_core::EditError::StaleRevision {
            expected: stale_base,
            found: current,
        })
    );

    let travel_err = e
        .transact(
            document,
            stale_base,
            Change::Travel(Travel::Undo),
            Origin::History,
        )
        .unwrap_err();
    assert_eq!(
        travel_err,
        TransactError::Edit(strop_core::EditError::StaleRevision {
            expected: stale_base,
            found: current,
        })
    );
}
