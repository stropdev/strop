//! The open step, the cost of moving, what a step remembers, and the
//! bounded snapshot: the parts of the tree the navigation tests do not reach.
use super::*;
use crate::selection::{Selection, SelectionSet};

fn edit(at: usize, text: &str, kind: EditKind) -> Edit {
    Edit {
        at,
        text: text.into(),
        kind,
    }
}

fn begin(history: &mut History) {
    history.ensure_open();
}

fn commit(history: &mut History) {
    history.commit_unless_stepping(None);
}

/// One committed step of `texts.len()` edits, the first at `at`.
fn step(history: &mut History, at: usize, texts: &[&str]) {
    begin(history);
    for (k, text) in texts.iter().enumerate() {
        history.record(
            edit(at + k, text, EditKind::Delete),
            edit(at + k, text, EditKind::Insert),
        );
    }
    commit(history);
}

/// Revisions: 1 (1 edit, at 3), 2 (2 edits, child of 1, at 7), 3 (4 edits,
/// child of 1, a branch, at 5), 4 (8 edits, child of 2). Standing on 4.
fn tree() -> History {
    let mut h = History::default();
    step(&mut h, 3, &["a"]);
    step(&mut h, 7, &["b", "b"]);
    h.undo_ops();
    step(&mut h, 5, &["c", "c", "c", "c"]);
    h.ops_to(2).unwrap();
    step(&mut h, 9, &["d"; 8]);
    h
}

#[test]
fn the_cost_of_a_move_is_the_number_of_edits_it_applies() {
    let mut actions = vec![HistoryAction::Undo, HistoryAction::Redo];
    actions.extend((0..5).map(HistoryAction::Jump));
    // every revision as the starting point, with and without an open step
    for start in 0..5 {
        for pending in [0, 3] {
            for action in &actions {
                let mut h = tree();
                h.ops_to(start).unwrap();
                if pending > 0 {
                    begin(&mut h);
                    for k in 0..pending {
                        h.record(
                            edit(k, "p", EditKind::Delete),
                            edit(k, "p", EditKind::Insert),
                        );
                    }
                }
                let cost = h.movement_cost(*action);
                let applied = h.navigate(*action).map(|ops| ops.len());
                assert_eq!(
                    cost,
                    applied,
                    "from {start} with {pending} pending, {:?}",
                    match action {
                        HistoryAction::Undo => "undo".to_owned(),
                        HistoryAction::Redo => "redo".to_owned(),
                        HistoryAction::Jump(to) => format!("jump {to}"),
                    }
                );
            }
        }
    }
}

#[test]
fn some_costs_are_known_by_hand() {
    let mut h = tree();
    assert_eq!(h.movement_cost(HistoryAction::Undo), Some(8));
    assert_eq!(h.movement_cost(HistoryAction::Redo), None);
    // 4 to 3: undo 4 (8) and 2 (2), redo 3 (4)
    assert_eq!(h.movement_cost(HistoryAction::Jump(3)), Some(14));
    assert_eq!(h.movement_cost(HistoryAction::Jump(4)), Some(0));
    assert_eq!(h.movement_cost(HistoryAction::Jump(5)), None);
    assert_eq!(h.movement_cost(HistoryAction::Jump(0)), Some(11));
    h.ops_to(0).unwrap();
    assert_eq!(h.movement_cost(HistoryAction::Undo), None);
    assert_eq!(h.movement_cost(HistoryAction::Redo), Some(1));
    // an open step is undone first, and cannot be redone past
    begin(&mut h);
    h.record(
        edit(0, "x", EditKind::Delete),
        edit(0, "x", EditKind::Insert),
    );
    h.record(
        edit(1, "y", EditKind::Delete),
        edit(1, "y", EditKind::Insert),
    );
    assert_eq!(h.movement_cost(HistoryAction::Undo), Some(2));
    assert_eq!(h.movement_cost(HistoryAction::Redo), None);
    assert_eq!(h.movement_cost(HistoryAction::Jump(1)), Some(3));
}

#[test]
fn a_jump_leaves_redo_on_the_branch_it_walked() {
    let mut h = tree();
    h.ops_to(3).unwrap();
    h.undo_ops();
    // 3's parent is 1 and the last walked child of 1 is 3
    assert_eq!(h.undone(), Some(3));
    let redo = h.redo_ops().unwrap();
    assert_eq!(redo.len(), 4);
    h.ops_to(4).unwrap();
    h.ops_to(1).unwrap();
    assert_eq!(h.undone(), Some(2));
    assert_eq!(h.redo_ops().unwrap().len(), 2);
}

#[test]
fn a_step_commits_only_when_the_outermost_one_closes() {
    let mut h = History::default();
    assert!(!h.open());
    let outer = h.open_step();
    assert!(h.open());
    assert!(h.stepping());
    h.record(
        edit(0, "a", EditKind::Delete),
        edit(0, "a", EditKind::Insert),
    );
    commit(&mut h);
    assert_eq!((h.depth(), h.open()), (1, true));
    let inner = h.open_step();
    h.record(
        edit(1, "b", EditKind::Delete),
        edit(1, "b", EditKind::Insert),
    );
    assert_eq!(h.close_step(inner, None), Closed::Joined);
    assert!(h.stepping());
    // the outer step is still open: nothing is committed
    assert_eq!((h.depth(), h.open(), h.can_undo()), (1, true, false));
    commit(&mut h);
    assert_eq!(h.depth(), 1);
    assert!(matches!(h.close_step(outer, None), Closed::Committed(_)));
    assert!(!h.stepping());
    assert_eq!((h.depth(), h.open(), h.can_undo()), (2, false, true));
    // one node with both edits
    assert_eq!(h.undo_ops().unwrap().len(), 2);
    // closing a step that recorded nothing leaves no node
    let empty = h.open_step();
    assert_eq!(h.close_step(empty, None), Closed::Empty);
    assert_eq!(h.depth(), 2);
    let step = h.open_step();
    h.record(
        edit(0, "c", EditKind::Delete),
        edit(0, "c", EditKind::Insert),
    );
    assert!(matches!(h.close_step(step, None), Closed::Committed(r) if r.index() == 2));
    assert_eq!(h.depth(), 3);
}

#[test]
fn a_begun_step_is_open_until_it_commits_and_empty_steps_leave_no_revision() {
    let mut h = History::default();
    begin(&mut h);
    assert!(h.open());
    assert_eq!(h.committed_position(), Some(0));
    commit(&mut h);
    assert!(!h.open());
    assert_eq!(h.depth(), 1);
    begin(&mut h);
    h.record(
        edit(0, "a", EditKind::Delete),
        edit(0, "a", EditKind::Insert),
    );
    assert!(h.open());
    assert_eq!(h.committed_position(), None);
    commit(&mut h);
    assert_eq!(h.committed_position(), Some(1));
    assert_eq!(h.witness().pending, None);
    begin(&mut h);
    h.record(
        edit(0, "b", EditKind::Delete),
        edit(0, "b", EditKind::Insert),
    );
    assert_eq!(h.witness().pending, Some((1, 1)));
}

#[test]
fn an_edit_reference_finds_its_inserted_text_open_or_committed() {
    let mut h = History::default();
    begin(&mut h);
    let open = h.record(
        edit(0, "abc", EditKind::Delete),
        edit(0, "abc", EditKind::Insert),
    );
    let removal = h.record(
        edit(3, "xyz", EditKind::Insert),
        edit(3, "xyz", EditKind::Delete),
    );
    assert_eq!(
        open,
        EditRef {
            revision: 1,
            index: 0
        }
    );
    assert_eq!(
        removal,
        EditRef {
            revision: 1,
            index: 1
        }
    );
    assert_eq!(h.inserted_text(open), Some("abc"));
    assert_eq!(h.inserted_text(removal), None);
    assert_eq!(
        h.inserted_text(EditRef {
            revision: 1,
            index: 2
        }),
        None
    );
    commit(&mut h);
    assert_eq!(h.inserted_text(open), Some("abc"));
    assert_eq!(h.inserted_text(removal), None);
    assert_eq!(
        h.inserted_text(EditRef {
            revision: 1,
            index: 2
        }),
        None
    );
    assert_eq!(
        h.inserted_text(EditRef {
            revision: 0,
            index: 0
        }),
        None
    );
    // no step is open: a reference past the last revision names nothing
    assert_eq!(
        h.inserted_text(EditRef {
            revision: 2,
            index: 0
        }),
        None
    );
    assert_eq!(
        h.inserted_text(EditRef {
            revision: 9,
            index: 0
        }),
        None
    );
}

#[test]
fn the_change_list_runs_newest_first_along_the_current_branch() {
    let mut h = History::default();
    assert!(h.change_positions().is_empty());
    step(&mut h, 3, &["a", "a"]);
    step(&mut h, 7, &["b"]);
    assert_eq!(h.change_positions(), vec![7, 3]);
    h.undo_ops();
    assert_eq!(h.change_positions(), vec![3]);
    h.undo_ops();
    assert!(h.change_positions().is_empty());
    let mut h = tree();
    assert_eq!(h.change_positions(), vec![9, 7, 3]);
    h.ops_to(3).unwrap();
    assert_eq!(h.change_positions(), vec![5, 3]);
}

#[test]
fn the_change_list_tracks_newer_insertions_and_deletions_in_bytes() {
    let mut h = History::default();
    // Starting with "abcd", append x, insert 日 after a, then remove b.
    step(&mut h, 4, &["x"]);
    step(&mut h, 1, &["日"]);
    assert_eq!(h.change_positions(), [1, 7]);
    let remove = h.open_step();
    h.record(
        edit(4, "b", EditKind::Insert),
        edit(4, "b", EditKind::Delete),
    );
    assert!(matches!(h.close_step(remove, None), Closed::Committed(_)));
    assert_eq!(h.change_positions(), [4, 1, 6]);
    h.undo_ops();
    assert_eq!(h.change_positions(), [1, 7]);
}

#[test]
fn a_step_keeps_the_selections_it_began_from_and_left() {
    let mut h = History::default();
    step(&mut h, 0, &["a"]);
    let before = SelectionSet::default();
    let mut after = SelectionSet::default();
    after.set_head(4);
    assert!(h.selections(1).is_none());
    h.keep_selections(1, before.clone(), after.clone());
    let kept = h.selections(1).unwrap();
    assert_eq!(kept.0.primary(), before.primary());
    assert_eq!(kept.1.primary(), after.primary());
    // the root sentinel and unknown revisions keep nothing
    h.keep_selections(0, before.clone(), after.clone());
    assert!(h.selections(0).is_none());
    h.keep_selections(7, before, after);
    assert!(h.selections(7).is_none());
    assert_eq!(Selection::cursor(0).head, 0);
}

#[test]
fn a_snapshot_keeps_the_newest_steps_that_fit_both_bounds() {
    let mut h = History::default();
    step(&mut h, 0, &["aa"]);
    step(&mut h, 10, &["bb"]);
    step(&mut h, 20, &["cc"]);
    // each step is 4 bytes (undo and redo text)
    let sizes = |s: &History| (s.depth(), s.can_undo());
    assert_eq!(sizes(&h.snapshot(10, 100)), (4, true));
    assert_eq!(sizes(&h.snapshot(3, 12)), (4, true));
    assert_eq!(sizes(&h.snapshot(2, 100)), (3, true));
    assert_eq!(sizes(&h.snapshot(1, 100)), (2, true));
    assert_eq!(sizes(&h.snapshot(0, 100)), (1, false));
    assert_eq!(sizes(&h.snapshot(10, 11)), (3, true));
    assert_eq!(sizes(&h.snapshot(10, 8)), (3, true));
    assert_eq!(sizes(&h.snapshot(10, 7)), (2, true));
    assert_eq!(sizes(&h.snapshot(10, 3)), (1, false));
    // the kept steps are the newest, in order, and replay as the original did
    let mut kept = h.snapshot(2, 100);
    assert_eq!(kept.change_positions(), vec![20, 10]);
    assert_eq!(kept.undo_ops().unwrap()[0].text, "cc");
    assert_eq!(kept.undo_ops().unwrap()[0].text, "bb");
    assert!(kept.undo_ops().is_none());
}

#[test]
fn a_snapshot_takes_the_open_step_first_or_gives_up_history() {
    let mut h = History::default();
    step(&mut h, 0, &["aa"]);
    begin(&mut h);
    h.record(
        edit(5, "zz", EditKind::Delete),
        edit(5, "zz", EditKind::Insert),
    );
    // pending (4 bytes) and the step below it
    let kept = h.snapshot(10, 8);
    assert_eq!(kept.depth(), 3);
    // the open step alone fits; the step below it does not
    let kept = h.snapshot(10, 7);
    assert_eq!(kept.depth(), 2);
    assert_eq!(kept.change_positions(), vec![5]);
    // the open step does not fit: no history at all, never a gap
    let none = h.snapshot(10, 3);
    assert_eq!(none.depth(), 1);
    assert!(!none.can_undo());
    // an empty open step is not a step
    let mut h = History::default();
    step(&mut h, 0, &["aa"]);
    begin(&mut h);
    assert_eq!(h.snapshot(10, 100).depth(), 2);
    // a step too large for the byte bound ends the chain, however many fit
    let mut h = History::default();
    step(&mut h, 0, &["aa"]);
    step(&mut h, 4, &["bbbbbbbbbbbbbbbb"]);
    step(&mut h, 8, &["cc"]);
    assert_eq!(h.snapshot(10, 20).depth(), 2);
}

#[test]
fn history_conforms_to_tauten_machine_model() {
    // Evaluation of tauten::machine::{Machine, WorldDriver} + #[derive(tauten::Conform)] (#1187).
    use tauten::machine::{verify_driver_conformance, Machine, WorldDriver};

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct HistoryModelState {
        depth: usize,
        cursor: usize,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum HistoryEvent {
        Commit(String),
        Undo,
        Redo,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum HistoryCmd {
        Committed,
        Undone(bool),
        Redone(bool),
    }

    #[derive(tauten::Conform)]
    struct HistoryMachine;

    impl Machine for HistoryMachine {
        type State = HistoryModelState;
        type Event = HistoryEvent;
        type Command = HistoryCmd;

        fn invariant(state: &Self::State) -> bool {
            state.cursor <= state.depth
        }

        fn step(state: &Self::State, event: Self::Event) -> (Self::State, Vec<Self::Command>) {
            match event {
                HistoryEvent::Commit(_) => (
                    HistoryModelState {
                        depth: state.cursor + 1,
                        cursor: state.cursor + 1,
                    },
                    vec![HistoryCmd::Committed],
                ),
                HistoryEvent::Undo => {
                    if state.cursor > 0 {
                        (
                            HistoryModelState {
                                depth: state.depth,
                                cursor: state.cursor - 1,
                            },
                            vec![HistoryCmd::Undone(true)],
                        )
                    } else {
                        (state.clone(), vec![HistoryCmd::Undone(false)])
                    }
                }
                HistoryEvent::Redo => {
                    if state.cursor < state.depth {
                        (
                            HistoryModelState {
                                depth: state.depth,
                                cursor: state.cursor + 1,
                            },
                            vec![HistoryCmd::Redone(true)],
                        )
                    } else {
                        (state.clone(), vec![HistoryCmd::Redone(false)])
                    }
                }
            }
        }
    }

    struct HistoryDriver {
        history: History,
        depth: usize,
        cursor: usize,
        world_log: Vec<HistoryCmd>,
    }

    impl WorldDriver<HistoryMachine> for HistoryDriver {
        fn state(&self) -> HistoryModelState {
            HistoryModelState {
                depth: self.depth,
                cursor: self.cursor,
            }
        }

        fn handle(&mut self, event: HistoryEvent) -> Result<(), String> {
            match event {
                HistoryEvent::Commit(text) => {
                    let s = self.history.open_step();
                    self.history.record(
                        edit(0, &text, EditKind::Delete),
                        edit(0, &text, EditKind::Insert),
                    );
                    let closed = self.history.close_step(s, None);
                    if !matches!(closed, Closed::Committed(_)) {
                        return Err(format!("expected Committed, got {closed:?}"));
                    }
                    self.cursor += 1;
                    self.depth = self.cursor;
                    self.world_log.push(HistoryCmd::Committed);
                }
                HistoryEvent::Undo => {
                    let moved = self.history.undo_ops().is_some();
                    if moved {
                        self.cursor -= 1;
                    }
                    self.world_log.push(HistoryCmd::Undone(moved));
                }
                HistoryEvent::Redo => {
                    let moved = self.history.redo_ops().is_some();
                    if moved {
                        self.cursor += 1;
                    }
                    self.world_log.push(HistoryCmd::Redone(moved));
                }
            }
            Ok(())
        }

        fn drain_world_log(&mut self) -> Vec<HistoryCmd> {
            std::mem::take(&mut self.world_log)
        }
    }

    let initial = HistoryModelState {
        depth: 0,
        cursor: 0,
    };
    let mut driver = HistoryDriver {
        history: History::default(),
        depth: 0,
        cursor: 0,
        world_log: Vec::new(),
    };
    let events = [
        HistoryEvent::Undo,
        HistoryEvent::Commit("a".into()),
        HistoryEvent::Commit("b".into()),
        HistoryEvent::Undo,
        HistoryEvent::Redo,
        HistoryEvent::Redo,
        HistoryEvent::Undo,
        HistoryEvent::Commit("c".into()),
        HistoryEvent::Redo,
    ];
    let final_state = verify_driver_conformance::<HistoryMachine, _>(initial, &mut driver, &events)
        .expect("History driver conforms to HistoryMachine");
    assert_eq!(
        final_state,
        HistoryModelState {
            depth: 2,
            cursor: 2
        }
    );
}
