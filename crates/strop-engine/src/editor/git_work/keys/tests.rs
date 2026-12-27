use super::*;
use strop_git::WorkingTree;

const REFUSAL: &str = "src/ledger.rs still has a conflict at line 31, so it is not staged";

fn snapshot() -> StatusView {
    let entry = |rel: &str, section, marker_line: Option<usize>| StatusEntry {
        section,
        change: match section {
            Section::Conflicts => Change::Conflicted,
            Section::Untracked => Change::Untracked,
            Section::Staged | Section::Unstaged => Change::Modified,
        },
        rel: rel.into(),
        marker_line,
        conflict_count: usize::from(marker_line.is_some()),
    };
    let tree = WorkingTree {
        entries: vec![
            entry("loose", Section::Untracked, None),
            entry("ready", Section::Staged, None),
            entry("src/ledger.rs", Section::Conflicts, Some(31)),
            entry("src/other.rs", Section::Conflicts, Some(1)),
            entry("src/resolved.rs", Section::Conflicts, None),
            entry("title.md", Section::Unstaged, None),
        ],
        ..WorkingTree::default()
    };
    let mut view = StatusView::default();
    view.install(tree, vec![]);
    view
}

fn file(view: &StatusView, index: usize) -> usize {
    view.line_of(StatusRow::File(index)).unwrap()
}

fn arm(view: &StatusView) -> Step {
    let action = decide(view, Rows::Cursor(file(view, 2)), Key::Char('s'), None);
    let Action::Await(step @ Step::StageMarked { .. }) = action else {
        panic!("first s must wait, without a mutation");
    };
    assert!(matches!(&step, Step::StageMarked { prompt, .. } if prompt == REFUSAL));
    step
}

fn stages(action: Action, paths: &[&str], refusal: Option<&str>) {
    let Action::Mutate {
        rel,
        op: MutationOp::StageFiles { entries, skipped },
    } = action
    else {
        panic!("expected a file mutation");
    };
    assert_eq!(rel, entries[0].rel);
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.rel.as_path())
            .collect::<Vec<_>>(),
        paths.iter().map(std::path::Path::new).collect::<Vec<_>>()
    );
    assert_eq!(skipped.as_deref(), refusal);
}

#[test]
fn only_the_next_s_on_that_file_overrides() {
    let view = snapshot();
    let here = || Rows::Cursor(file(&view, 2));
    let next = |rows, key| decide(&view, rows, Key::Char(key), Some(arm(&view)));
    stages(next(here(), 's'), &["src/ledger.rs"], None);
    assert!(matches!(next(Rows::Cursor(file(&view, 3)), 's'),
        Action::Await(Step::StageMarked { rel, .. }) if rel == std::path::Path::new("src/other.rs")));
    assert!(matches!(next(here(), 'j'), Action::Pass));
    assert!(matches!(next(here(), '-'), Action::Say(message) if message == REFUSAL));
    assert!(matches!(next(here(), 'u'), Action::Say(message) if message == "not staged"));
    stages(
        decide(&view, Rows::Cursor(file(&view, 4)), Key::Char('s'), None),
        &["src/resolved.rs"],
        None,
    );
}

#[test]
fn batches_keep_the_clean_files_and_name_the_first_refusal() {
    let view = snapshot();
    let first = file(&view, 2);
    let last = file(&view, 5);
    let selection = |end| Rows::Selection(first..=end);
    let press = |rows, key| decide(&view, rows, Key::Char(key), Some(arm(&view)));
    for end in [first, file(&view, 3)] {
        assert!(matches!(press(selection(end), 's'), Action::Say(message) if message == REFUSAL));
    }
    stages(
        press(selection(last), 's'),
        &["src/resolved.rs", "title.md"],
        Some(REFUSAL),
    );
    let heading = view
        .line_of(StatusRow::Section(Section::Conflicts))
        .unwrap();
    for key in ['s', '-'] {
        stages(
            press(Rows::Cursor(heading), key),
            &["src/resolved.rs"],
            Some(REFUSAL),
        );
    }
    stages(
        press(Rows::Cursor(first), 'S'),
        &["src/resolved.rs", "title.md", "loose"],
        Some(REFUSAL),
    );
}

#[test]
fn cc_checks_the_section_not_the_markers() {
    let mut view = snapshot();
    let mut tree = view.tree.clone();
    tree.entries.retain(|entry| entry.marker_line.is_none());
    view.install(tree.clone(), vec![]);
    let commit = |view: &StatusView| {
        let Action::Await(step) = decide(view, Rows::Cursor(0), Key::Char('c'), None) else {
            panic!("first c must wait");
        };
        decide(view, Rows::Cursor(0), Key::Char('c'), Some(step))
    };
    assert!(matches!(commit(&view), Action::Say(message) if message.contains("conflicts")));
    tree.entries
        .retain(|entry| entry.section != Section::Conflicts);
    view.install(tree, vec![]);
    assert!(matches!(commit(&view), Action::Commit { amend: false }));
}

#[test]
fn counted_status_stops_use_files_only_without_expanded_hunks() {
    let mut view = snapshot();
    view.rows = vec![StatusRow::Head, StatusRow::File(0), StatusRow::File(1)];
    assert_eq!(
        status_step(&view, 0, true, 2),
        Movement {
            target: Some(2),
            boundary: None
        }
    );
    assert_eq!(
        status_step(&view, 2, false, usize::MAX),
        Movement {
            target: Some(1),
            boundary: Some("no more files")
        }
    );
    view.rows.push(StatusRow::HunkHeader { entry: 1, hunk: 0 });
    assert_eq!(
        status_step(&view, 0, true, 1),
        Movement {
            target: Some(3),
            boundary: None
        }
    );
    assert_eq!(
        status_step(&view, 3, false, 1),
        Movement {
            target: None,
            boundary: Some("no more hunks")
        }
    );
}
