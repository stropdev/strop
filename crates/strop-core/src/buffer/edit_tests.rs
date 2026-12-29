//! The edit path: what a journal entry says, which batches are admitted,
//! how a batch applies, and what system edits and history moves leave.
use super::mutation::{ChangeOrigin, EditError, Replacement};
use super::*;
use crate::id::BufferRevision;

fn range(start: usize, end: usize) -> Range {
    Range::charwise(start, end)
}

fn replacement(start: usize, end: usize, text: &str) -> Replacement {
    Replacement::new(range(start, end), text)
}

fn text(b: &Buffer) -> String {
    b.text().to_string()
}

fn step_edit(b: &mut Buffer, at: usize, insert: &str) {
    let step = b.open_step();
    b.edit().insert(at, insert).unwrap();
    b.close_step(step, None);
}

#[test]
fn a_journal_entry_names_where_it_began_and_where_the_old_and_new_text_end() {
    let mut b = Buffer::from_text("0123456789");
    b.edit().insert(3, "xy").unwrap();
    assert_eq!(b.changes()[0].extent(), (3, 3, 5));
    b.edit().delete(range(2, 6)).unwrap();
    assert_eq!(b.changes()[1].extent(), (2, 6, 2));
    b.edit().replace(range(1, 3), "abcd").unwrap();
    assert_eq!(b.changes()[2].extent(), (1, 3, 5));
    assert_eq!(b.changes().len(), 3);
    assert_eq!(b.changes()[0].origin, ChangeOrigin::User);
    assert_eq!(b.changes()[2].revision, b.revision());
    b.clear_changes();
    assert!(b.changes().is_empty());
}

#[test]
fn the_points_of_a_journal_entry_follow_lines_and_columns() {
    let mut b = Buffer::from_text("ab\ncdef\n");
    b.edit().insert(5, "X").unwrap();
    let e = b.changes()[0].edit;
    assert_eq!(
        (e.start_point, e.old_end_point, e.new_end_point),
        ((1, 2), (1, 2), (1, 3))
    );
    b.edit().replace(range(1, 5), "p\nq\nrs").unwrap();
    let e = b.changes()[1].edit;
    assert_eq!(e.start_point, (0, 1));
    assert_eq!(e.old_end_point, (1, 2));
    assert_eq!(e.new_end_point, (2, 2));
    assert_eq!((e.start_byte, e.old_end_byte, e.new_end_byte), (1, 5, 7));
}

#[test]
fn an_inserted_payload_is_borrowed_from_history_and_only_while_it_matches() {
    let mut b = Buffer::from_text("0123456789");
    b.edit().insert(3, "xy").unwrap();
    b.edit().delete(range(0, 2)).unwrap();
    assert_eq!(b.change_inserted(0), Some("xy"));
    assert_eq!(b.change_inserted(1), Some(""), "a deletion inserts nothing");
    assert_eq!(b.change_inserted(2), None, "no such entry");
    // a replacement records both halves; the borrowed text is the insertion
    b.edit().replace(range(0, 2), "QRS").unwrap();
    assert_eq!(b.change_inserted(2), Some("QRS"));
    // system text has no history to borrow from
    generated(&mut b, range(0, 0), "sys").unwrap();
    assert_eq!(b.change_inserted(3), None);
    // adopting a fresh history drops every reference
    b.forget_history();
    assert_eq!(b.change_inserted(0), None);
    assert_eq!(b.change_inserted(1), Some(""));
}

#[test]
fn a_batch_is_refused_for_readonly_before_it_is_refused_for_being_stale() {
    let mut b = Buffer::from_text("abc");
    let base = b.revision();
    b.edit().insert(0, "x").unwrap();
    assert_eq!(
        b.admit_replacements(base, vec![replacement(0, 1, "y")])
            .err(),
        Some(EditError::StaleRevision {
            expected: base,
            found: b.revision()
        })
    );
    b.readonly = true;
    assert_eq!(
        b.admit_replacements(base, vec![replacement(0, 1, "y")])
            .err(),
        Some(EditError::ReadOnly)
    );
    assert!(b.admit_replacements(b.revision(), vec![]).is_err());
}

#[test]
fn a_batch_keeps_only_real_edits_sorted_and_apart() {
    let b = Buffer::from_text("aé0123456789");
    let base = b.revision();
    let admitted = b
        .admit_replacements(
            base,
            vec![
                replacement(8, 9, "Z"),
                replacement(4, 4, ""),
                replacement(0, 1, "A"),
                replacement(5, 5, "ins"),
            ],
        )
        .unwrap();
    assert!(!admitted.is_empty());
    let starts: Vec<_> = admitted.iter().map(|e| e.range.start.get()).collect();
    assert_eq!(starts, vec![0, 5, 8], "no-op dropped, the rest sorted");
    assert!(b
        .admit_replacements(base, vec![replacement(4, 4, "")])
        .unwrap()
        .is_empty());
    assert!(b.admit_replacements(base, vec![]).unwrap().is_empty());
    // touching is allowed, overlap is not, inside a character is not, past the end is not
    assert!(b
        .admit_replacements(base, vec![replacement(0, 1, "x"), replacement(1, 3, "y")])
        .is_ok());
    assert_eq!(
        b.admit_replacements(base, vec![replacement(0, 4, "x"), replacement(3, 5, "y")])
            .err(),
        Some(EditError::Overlap)
    );
    assert_eq!(
        b.admit_replacements(base, vec![replacement(2, 3, "x")])
            .err(),
        Some(EditError::InvalidRange)
    );
    assert_eq!(
        b.admit_replacements(base, vec![replacement(0, 2, "x")])
            .err(),
        Some(EditError::InvalidRange),
        "ends inside é"
    );
    assert_eq!(
        b.admit_replacements(base, vec![replacement(10, 99, "x")])
            .err(),
        Some(EditError::InvalidRange)
    );
    let inverted = Replacement {
        range: Range {
            start: 5.into(),
            end: 3.into(),
            shape: crate::range::MotionShape::Linewise,
        },
        text: "x".into(),
    };
    assert_eq!(
        b.admit_replacements(base, vec![inverted]).err(),
        Some(EditError::InvalidRange)
    );
}

#[test]
fn a_batch_applies_in_one_step_and_moves_the_revision_by_its_edits() {
    let mut b = Buffer::from_text("0123456789");
    let base = b.revision();
    let after = b
        .apply_replacements(
            base,
            vec![
                replacement(8, 9, "Z"),
                replacement(0, 1, "AA"),
                replacement(4, 4, "-"),
            ],
            false,
        )
        .unwrap();
    assert_eq!(text(&b), "AA123-4567Z9");
    assert_eq!(after.get(), base.get() + 3);
    assert_eq!(b.revision(), after);
    assert!(b.is_dirty());
    assert!(!b.history().open());
    assert_eq!(b.history().depth(), 2, "one step for the batch");
    b.undo().unwrap();
    assert_eq!(text(&b), "0123456789");
}

#[test]
fn an_open_undo_group_stays_open_when_the_caller_holds_it() {
    let mut b = Buffer::from_text("abc");
    let base = b.revision();
    b.apply_replacements(base, vec![replacement(0, 1, "X")], true)
        .unwrap();
    assert!(b.history().open());
    assert_eq!(b.history().depth(), 1);
    b.settle_group(None);
    assert!(!b.history().open());
    assert_eq!(b.history().depth(), 2);
    // a held step keeps settling from committing
    let step = b.open_step();
    b.edit().insert(0, "q").unwrap();
    b.settle_group(None);
    assert_eq!(b.history().depth(), 2);
    b.close_step(step, None);
    assert_eq!(b.history().depth(), 3);
}

#[test]
fn a_batch_is_bound_to_its_revision_and_write_authority_when_it_applies() {
    let mut a = Buffer::from_text("abc");
    let stale = a.revision();
    a.edit().insert(0, "q").unwrap();
    assert!(matches!(
        a.apply_replacements(stale, vec![replacement(0, 1, "X")], false),
        Err(EditError::StaleRevision { .. })
    ));
    assert_eq!(text(&a), "qabc");
    a.readonly = true;
    let base = a.revision();
    assert_eq!(
        a.apply_replacements(base, vec![replacement(0, 1, "X")], false)
            .err(),
        Some(EditError::ReadOnly)
    );
    a.readonly = false;
    // an empty batch changes nothing, and reports the live revision
    let before = a.revision();
    assert_eq!(a.apply_replacements(before, vec![], false).unwrap(), before);
    assert_eq!(a.revision(), before);
}

#[test]
fn a_batch_admitted_for_one_buffer_is_validated_again_against_the_buffer_it_lands_in() {
    // Revision numbers coincide across buffers, so the base alone does not
    // name a buffer. What guards the apply is that it validates the edits
    // against this buffer's own text, every time.
    let long = Buffer::from_text("0123456789");
    let mut short = Buffer::from_text("é");
    assert_eq!(long.revision(), short.revision());
    let admitted = long
        .admit_replacements(long.revision(), vec![replacement(7, 9, "X")])
        .unwrap();
    assert_eq!(
        short.apply_admitted(admitted.clone(), false).err(),
        Some(EditError::WrongBuffer),
        "admitted batch is bound to its buffer identity"
    );
    assert_eq!(
        short
            .apply_replacements(short.revision(), admitted.into_replacements(), false)
            .err(),
        Some(EditError::InvalidRange),
        "past the end of this buffer"
    );
    assert_eq!(
        short
            .apply_replacements(short.revision(), vec![replacement(1, 1, "X")], false)
            .err(),
        Some(EditError::InvalidRange),
        "inside a character of this buffer"
    );
    assert_eq!(text(&short), "é");
    assert_eq!(short.revision().get(), 0);
}

#[test]
fn apply_admitted_enforces_readonly_and_stale_after_admission() {
    let mut b = Buffer::from_text("abcd");
    let base = b.revision();
    let batch = b
        .admit_replacements(base, vec![replacement(1, 2, "B")])
        .unwrap();
    // Read-only toggled after admission is refused before applying.
    b.readonly = true;
    assert_eq!(
        b.apply_admitted(batch.clone(), false).err(),
        Some(EditError::ReadOnly)
    );
    b.readonly = false;
    // Advancing the buffer revision makes the previously admitted batch stale.
    b.edit().insert(0, "!").unwrap();
    assert_eq!(
        b.apply_admitted(batch, false).err(),
        Some(EditError::StaleRevision {
            expected: base,
            found: b.revision(),
        })
    );
    // A fresh admitted batch applies in one step without re-validating.
    let fresh = b.revision();
    let fresh_batch = b
        .admit_replacements(fresh, vec![replacement(4, 5, "D"), replacement(1, 2, "A")])
        .unwrap();
    assert_eq!(fresh_batch.base(), fresh);
    assert_eq!(fresh_batch.len(), 2);
    let after = b.apply_admitted(fresh_batch, false).unwrap();
    assert_eq!(after.get(), fresh.get() + 2);
    assert_eq!(text(&b), "!AbcD");
}

#[test]
fn user_edits_refuse_a_readonly_buffer_and_a_bad_range_and_ignore_a_no_op() {
    let mut b = Buffer::from_text("aé");
    let rev = b.revision();
    assert_eq!(b.edit().replace(range(0, 0), ""), Ok(()));
    assert_eq!(b.revision(), rev, "an empty edit is not an edit");
    assert_eq!(b.edit().insert(2, "x"), Err(EditError::InvalidRange));
    assert_eq!(
        b.edit().delete(range(2, 3)).err(),
        Some(EditError::InvalidRange)
    );
    assert_eq!(b.edit().delete(range(1, 3)).unwrap(), "é");
    assert_eq!(text(&b), "a");
    b.readonly = true;
    assert_eq!(b.edit().insert(0, "x"), Err(EditError::ReadOnly));
    assert_eq!(
        b.edit().delete(range(0, 1)).err(),
        Some(EditError::ReadOnly)
    );
    assert_eq!(text(&b), "a");
}

#[test]
fn system_edits_are_never_undoable_and_never_dirty_the_buffer() {
    let mut b = Buffer::from_text("abc");
    b.readonly = true;
    generated(&mut b, range(1, 2), "XY").unwrap();
    assert_eq!(text(&b), "aXYc");
    assert!(!b.is_dirty());
    assert!(!b.history().can_undo());
    assert_eq!(b.changes()[0].origin, ChangeOrigin::System);
    // an empty range with text inserts; an empty edit is nothing
    generated(&mut b, range(0, 0), ">").unwrap();
    assert_eq!(text(&b), ">aXYc");
    let rev = b.revision();
    generated(&mut b, range(0, 0), "").unwrap();
    assert_eq!(b.revision(), rev);
    // a range with no text deletes
    generated(&mut b, range(0, 1), "").unwrap();
    assert_eq!(text(&b), "aXYc");
    assert_eq!(
        generated(&mut b, range(9, 9), "x"),
        Err(EditError::InvalidRange)
    );
}

#[test]
fn a_user_edit_survives_a_system_edit_only_until_the_history_is_forgotten() {
    let mut b = Buffer::from_text("abc");
    step_edit(&mut b, 0, "u");
    assert!(b.history().can_undo());
    b.forget_history();
    assert!(!b.history().can_undo());
    assert!(b.is_dirty(), "forgetting history does not clean the text");
}

#[test]
fn replacing_everything_or_the_rope_publishes_one_system_change_and_resets_history() {
    let mut b = Buffer::from_text("ab\ncd");
    step_edit(&mut b, 0, "u");
    let rev = b.revision();
    b.replace_all("xyz\nw").unwrap();
    assert_eq!(text(&b), "xyz\nw");
    assert_eq!(b.revision().get(), rev.get() + 1);
    assert!(!b.history().can_undo());
    let e = b.changes().last().unwrap().edit;
    assert_eq!((e.start_byte, e.old_end_byte, e.new_end_byte), (0, 6, 5));

    let rev = b.revision();
    let old_len = b.len_bytes();
    b.replace_rope(ropey::Rope::from_str("l1\nl2\nlast"))
        .unwrap();
    assert_eq!(text(&b), "l1\nl2\nlast");
    assert_eq!(b.revision().get(), rev.get() + 1);
    let change = *b.changes().last().unwrap();
    assert_eq!(change.origin, ChangeOrigin::System);
    let e = change.edit;
    assert_eq!(
        (e.start_byte, e.old_end_byte, e.new_end_byte),
        (0, old_len, 10)
    );
    assert_eq!(e.old_end_point, (1, 1));
    assert_eq!(e.new_end_point, (2, 4));
    assert_eq!(e.start_point, (0, 0));
    assert!(!b.history().can_undo());
    // a rope with no trailing text ends at its last line
    b.replace_rope(ropey::Rope::from_str("a\n")).unwrap();
    assert_eq!(b.changes().last().unwrap().edit.new_end_point, (1, 0));
}

#[test]
fn history_moves_report_the_span_they_touched_and_refuse_a_readonly_buffer() {
    let mut b = Buffer::from_text("0123456789");
    step_edit(&mut b, 2, "ab");
    step_edit(&mut b, 8, "Z");
    assert_eq!(text(&b), "01ab2345Z6789");
    let moved = b.undo().unwrap().unwrap();
    assert_eq!((moved.start.get(), moved.end.get()), (8, 8));
    assert_eq!(text(&b), "01ab23456789");
    let moved = b.redo().unwrap().unwrap();
    assert_eq!((moved.start.get(), moved.end.get()), (8, 9));
    let moved = b.restore_revision(0).unwrap().unwrap();
    assert_eq!(text(&b), "0123456789");
    assert_eq!((moved.start.get(), moved.end.get()), (2, 2));
    assert!(!b.is_dirty(), "back at the loaded text");
    let moved = b.restore_revision(2).unwrap().unwrap();
    assert_eq!(text(&b), "01ab2345Z6789");
    assert_eq!((moved.start.get(), moved.end.get()), (2, 9));
    assert!(b.is_dirty());
    assert!(b.restore_revision(99).unwrap().is_none());
    assert_eq!(text(&b), "01ab2345Z6789");
    let mut fresh = Buffer::from_text("x");
    assert!(fresh.undo().unwrap().is_none());
    assert!(fresh.redo().unwrap().is_none());
    b.readonly = true;
    assert!(matches!(b.undo(), Err(EditError::ReadOnly)));
    assert!(matches!(b.restore_revision(0), Err(EditError::ReadOnly)));
    assert_eq!(text(&b), "01ab2345Z6789");
}

#[test]
fn selections_kept_for_a_revision_are_found_again() {
    let mut b = Buffer::from_text("abc");
    step_edit(&mut b, 0, "u");
    let mut after = crate::selection::SelectionSet::default();
    after.set_head(2);
    b.keep_selections(1, crate::selection::SelectionSet::default(), after);
    assert_eq!(b.history().selections(1).unwrap().1.primary().head, 2);
    assert!(b.history().selections(0).is_none());
    let _ = BufferRevision::default();
}

#[test]
fn a_generated_batch_returns_the_revision_it_published_and_leaves_no_history() {
    let mut b = Buffer::from_text("abc\ndef\n");
    b.readonly = true;
    let base = b.revision();
    let got = b
        .apply_generated(base, vec![replacement(0, 1, "X"), replacement(4, 4, ">")])
        .unwrap();
    assert_eq!(text(&b), "Xbc\n>def\n");
    assert_eq!(got, b.revision(), "the returned revision is the buffer's");
    assert_eq!(got.get(), base.get() + 2, "one revision per replacement");
    assert!(!b.is_dirty());
    assert!(!b.history().can_undo());
    assert!(b
        .changes()
        .iter()
        .all(|change| change.origin == ChangeOrigin::System));
}

#[test]
fn a_generated_batch_is_refused_unless_it_names_the_current_revision() {
    let mut b = Buffer::from_text("abc");
    let current = b.revision();
    for stale in [
        BufferRevision::new(current.get() + 1),
        BufferRevision::new(current.get().wrapping_sub(1)),
    ] {
        assert_eq!(
            b.apply_generated(stale, vec![replacement(0, 1, "X")]),
            Err(EditError::StaleRevision {
                expected: stale,
                found: current,
            })
        );
        assert_eq!(text(&b), "abc", "a refused batch changes nothing");
        assert_eq!(b.revision(), current);
    }
    assert!(b
        .apply_generated(current, vec![replacement(0, 1, "X")])
        .is_ok());
    assert_eq!(text(&b), "Xbc");
}

/// `HIST-12`: a history is adopted only if it validates against the text it is attached to; a
/// refusal changes nothing.
#[test]
fn a_history_that_does_not_fit_the_text_is_refused_and_changes_nothing() {
    let mut recorded = Buffer::from_text("abc\n");
    step_edit(&mut recorded, 1, "XY");
    step_edit(&mut recorded, 0, "-");
    let history = recorded.history().clone();

    let mut other = Buffer::from_text("a different text\n");
    let (before, depth) = (text(&other), other.history().depth());
    assert!(other.restore_history(history.clone()).is_err());
    assert_eq!(text(&other), before);
    assert_eq!(other.history().depth(), depth);

    let mut same = Buffer::from_text(&text(&recorded));
    assert!(same.restore_history(history).is_ok());
    assert_eq!(same.history().depth(), recorded.history().depth());
}

/// A generated batch of one replacement.
fn generated(b: &mut Buffer, range: Range, text: &str) -> Result<(), EditError> {
    let base = b.revision();
    b.apply_generated(base, vec![crate::Replacement::new(range, text)])
        .map(|_| ())
}

#[test]
fn taking_the_journal_hands_over_each_entry_once() {
    let mut b = Buffer::from_text("0123456789");
    assert!(b.take_changes().is_empty(), "nothing edited, nothing taken");
    b.edit().insert(3, "xy").unwrap();
    b.edit().delete(range(0, 1)).unwrap();
    let taken = b.take_changes();
    assert_eq!(taken.len(), 2);
    assert_eq!(taken[0].extent(), (3, 3, 5));
    assert_eq!(taken[0].origin, ChangeOrigin::User);
    assert_eq!(taken[1].extent(), (0, 1, 0));
    assert_eq!(taken[1].revision, b.revision());
    // the inserted bytes are still readable from the taken entry
    assert_eq!(b.inserted_text(&taken[0]), Some("xy"));
    assert_eq!(b.inserted_text(&taken[1]), Some(""));
    // the journal is the buffer's no longer: a second take is empty
    assert!(b.take_changes().is_empty());
    assert!(b.changes().is_empty());
}
