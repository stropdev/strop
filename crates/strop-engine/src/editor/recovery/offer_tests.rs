//! 0090 §3 recovery offer: opening a file with an earlier session's draft
//! asks first (vim `ATTENTION`), and a new session never destroys that
//! draft before the user answers.

use super::{store, Editor};
use crate::editor::InputOwner;
use std::path::{Path, PathBuf};
use strop_core::Buffer;

struct Fixture {
    _dir: tempfile::TempDir,
    cwd: PathBuf,
    state: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("project");
    std::fs::create_dir(&cwd).unwrap();
    Fixture {
        state: dir.path().join("state"),
        cwd,
        _dir: dir,
    }
}

impl Fixture {
    /// A started session: the earlier session's drafts are read first.
    fn session(&self) -> Editor {
        let mut editor = Editor::new_in(Buffer::from_text(""), self.cwd.clone());
        editor.world.state_dir = Some(self.state.clone());
        editor.recovery_read_prior();
        editor.wait_io().unwrap();
        editor
    }
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.cwd.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
    fn stored_labels(&self) -> Vec<String> {
        let local = crate::editor::namespace::LocalFs::default();
        store::load(
            local.as_port(),
            &store::checkpoint_path(&self.state, &self.cwd),
        )
        .unwrap()
        .map(|cohort| {
            cohort
                .header
                .records
                .iter()
                .map(|record| record.origin.label())
                .collect()
        })
        .unwrap_or_default()
    }
    /// A session that edited `a.txt` ("alpha" → "lpha") and crashed.
    fn crashed_draft(&self) -> PathBuf {
        let file = self.write("a.txt", "alpha\n");
        let mut editor = self.session();
        open(&mut editor, &file);
        editor.feed_text("x");
        editor.wait_io().unwrap();
        assert_eq!(self.stored_labels().len(), 1);
        drop(editor);
        file
    }
}

fn open(editor: &mut Editor, file: &Path) {
    editor.feed_text(&format!(":e {}\r", file.display()));
    editor.wait_io().unwrap();
}

#[test]
fn opening_a_file_with_a_draft_offers_it_and_recover_is_one_undo() {
    let fixture = fixture();
    let file = fixture.crashed_draft();
    let mut editor = fixture.session();
    open(&mut editor, &file);
    assert_eq!(editor.input_owner(), InputOwner::RecoveryOffer);
    let offer = editor.recovery_offer().unwrap();
    assert!(offer.path.ends_with("a.txt"), "{offer:?}");
    assert!(!offer.source_changed, "{offer:?}");
    assert_eq!(
        offer.comparison,
        crate::view::DraftComparison::Lines {
            added: 1,
            removed: 1
        }
    );
    // keys other than the four answers never reach the file
    editor.feed_text("x");
    assert_eq!(editor.buf().text().to_string(), "alpha\n");
    assert!(
        editor.message().contains("r recover"),
        "{}",
        editor.message()
    );
    editor.feed_text("r");
    assert_eq!(editor.input_owner(), InputOwner::Document);
    assert_eq!(editor.buf().text().to_string(), "lpha\n");
    assert!(editor.buf().is_dirty());
    assert_eq!(editor.buf().path.as_deref(), Some(file.as_path()));
    editor.feed_text("u");
    assert_eq!(editor.buf().text().to_string(), "alpha\n");
    assert!(!editor.buf().is_dirty(), "u returns to the file on disk");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "alpha\n");
}

#[test]
fn a_new_session_keeps_the_earlier_draft_until_answered() {
    let fixture = fixture();
    let a = fixture.crashed_draft();
    let b = fixture.write("b.txt", "beta\n");
    let mut editor = fixture.session();
    // editing another file publishes this session's checkpoint
    open(&mut editor, &b);
    editor.feed_text("x");
    editor.wait_io().unwrap();
    let labels = fixture.stored_labels();
    assert!(
        labels.iter().any(|label| label.ends_with("a.txt")),
        "{labels:?}"
    );
    assert!(
        labels.iter().any(|label| label.ends_with("b.txt")),
        "{labels:?}"
    );
    // `e` keeps the draft: edit the disk text, the draft stays listed
    editor.feed_text(":w\r");
    editor.wait_io().unwrap();
    open(&mut editor, &a);
    assert_eq!(editor.input_owner(), InputOwner::RecoveryOffer);
    editor.feed_text("e");
    assert_eq!(editor.input_owner(), InputOwner::Document);
    assert_eq!(editor.buf().text().to_string(), "alpha\n");
    assert!(!editor.buf().readonly);
    editor.wait_io().unwrap();
    assert!(fixture
        .stored_labels()
        .iter()
        .any(|label| label.ends_with("a.txt")));
}

#[test]
fn delete_drops_the_draft_for_good() {
    let fixture = fixture();
    let file = fixture.crashed_draft();
    let mut editor = fixture.session();
    open(&mut editor, &file);
    editor.feed_text("d");
    editor.wait_io().unwrap();
    assert_eq!(editor.input_owner(), InputOwner::Document);
    assert!(fixture.stored_labels().is_empty());
    drop(editor);
    let mut later = fixture.session();
    open(&mut later, &file);
    assert_eq!(
        later.input_owner(),
        InputOwner::Document,
        "nothing to offer"
    );
}

#[test]
fn read_only_keeps_the_draft_and_a_changed_file_is_flagged() {
    let fixture = fixture();
    let file = fixture.crashed_draft();
    std::fs::write(&file, "changed elsewhere\n").unwrap();
    let mut editor = fixture.session();
    open(&mut editor, &file);
    assert!(editor.recovery_offer().unwrap().source_changed);
    editor.feed_text("o");
    assert!(editor.buf().readonly);
    assert_eq!(editor.buf().text().to_string(), "changed elsewhere\n");
    editor.wait_io().unwrap();
    assert_eq!(fixture.stored_labels().len(), 1, "the draft is kept");
}

#[test]
fn a_revision_change_invalidates_both_the_counts_and_the_recover_choice() {
    let fixture = fixture();
    let path = fixture.write("a.txt", "original\n");
    let mut e = Editor::new_in(Buffer::from_text(""), fixture.cwd.clone());
    let id = e.open_fixture(&path).unwrap();
    e.fixture_recovery_draft(&path, "draft\n");
    e.recovery_offer_for(id);
    // A change from outside the offer's key stream lands before the result.
    e.step(id, |editor, _| {
        editor.apply_here(vec![strop_core::Replacement::new(
            strop_core::Range::charwise(0, 0),
            "new ",
        )]);
    });
    e.wait_io().unwrap();
    assert_eq!(
        e.recovery_offer().unwrap().comparison,
        crate::view::DraftComparison::Unavailable
    );
    e.feed_text("r");
    assert_eq!(e.buf().text(), "new original\n");
    assert!(e.recovery_offer().is_none());
    assert_eq!(e.files.recovery.prior[0].text.as_ref().unwrap(), "draft\n");
    assert!(e.message().contains("draft is kept"));
}

#[test]
fn a_queued_comparison_cannot_answer_a_later_offer() {
    use crate::view::DraftComparison;
    let fixture = fixture();
    let file = fixture.write("one.txt", "old\n");
    let mut e = Editor::new_in(Buffer::from_text(""), fixture.cwd.clone());
    let id = e.open_fixture(&file).unwrap();
    e.fixture_recovery_draft(&file, "new\nextra\n");
    e.fixture_recovery_draft(&file, "old\nsecond\n");
    e.recovery_offer_for(id);
    let queued = e.scheduler.recv_matching(std::time::Duration::from_secs(10), |delivery| {
        matches!(delivery, crate::effect::Delivery::Engine(event) if event.is_recovery())
    }).unwrap();
    assert_eq!(
        e.recovery_offer().unwrap().comparison,
        DraftComparison::Pending
    );
    e.feed_text("<esc>");
    assert!(e.recovery_offer().is_none());
    e.recovery_offer_for(id);
    e.handle_delivery(queued);
    assert_eq!(
        e.recovery_offer().unwrap().comparison,
        DraftComparison::Pending
    );
    e.wait_io().unwrap();
    assert_eq!(
        e.recovery_offer().unwrap().comparison,
        DraftComparison::Lines {
            added: 1,
            removed: 0
        }
    );
    e.feed_text("r");
    assert_eq!(e.buf().text(), "old\nsecond\n");
    assert_eq!(std::fs::read_to_string(file).unwrap(), "old\n");
}

#[test]
fn offer_age_and_comparison_replay_after_the_checkpoint_is_gone() {
    use crate::editor::events::Completion;
    use crate::editor::trace::{drive::Action, seed::Seed, tests::replay_nodes};
    use strop_core::trace::replay::{Tape, Tick};
    use strop_core::worker::Outcome;
    let fixture = fixture();
    let file = fixture.crashed_draft();
    let local = crate::editor::namespace::LocalFs::default();
    let stored = store::load(
        local.as_port(),
        &store::checkpoint_path(&fixture.state, &fixture.cwd),
    )
    .unwrap()
    .unwrap();
    let mut source = Buffer::from_text("alpha\n");
    source.path = Some(file);
    let mut e = Editor::new_in(source, fixture.cwd.clone());
    e.world.state_dir = Some(fixture.state.clone());
    e.world.tape = std::rc::Rc::new(Tape::fixture(|operation, _| match operation {
        "analysis.start" => Ok(serde_json::json!({"Ok":null})),
        _ => Err(std::io::Error::other(format!(
            "unexpected observation: {operation}"
        ))),
    }));
    e.world.tape.seed(&Seed::capture(&e).unwrap()).unwrap();
    let tick = Tick {
        monotonic_ms: 1,
        unix_seconds: i64::try_from(stored.header.captured_ms / 1000).unwrap() + 180,
    };
    e.recorded_action(
        Action::Start {
            open: None,
            watch: false,
        },
        tick,
    )
    .unwrap();
    let deliver = |request, result| {
        Action::Event(
            Completion::Recovery(Box::new(super::RecoveryDone {
                request,
                outcome: Outcome::Success(result),
            }))
            .into(),
        )
    };
    let request = e.files.recovery.loading.unwrap();
    e.recorded_action(
        deliver(
            request,
            super::RecoveryReport::Loaded(Some(Box::new(stored))),
        ),
        tick,
    )
    .unwrap();
    let request = e
        .files
        .recovery
        .offer
        .unwrap()
        .comparison
        .request()
        .unwrap();
    let counts = super::difference::count(
        e.buf().text(),
        e.files.recovery.prior[0].text.as_ref().unwrap(),
        || false,
    );
    e.recorded_action(
        deliver(request, super::RecoveryReport::Compared(counts)),
        tick,
    )
    .unwrap();
    let offered = e.recovery_offer().unwrap();
    assert_eq!(offered.saved, "3m ago");
    assert_eq!(
        offered.comparison,
        crate::view::DraftComparison::Lines {
            added: 1,
            removed: 1
        }
    );
    e.world.tape.finish().unwrap();
    let nodes = e.world.tape.fixture_nodes();
    drop(fixture);
    let replay = replay_nodes(nodes).unwrap();
    assert_eq!(replay.recovery_offer(), Some(offered));
}

/// `:q` before the startup read lands: the read finishes against an
/// editor with no documents and no panes, and must not reach for a
/// current file (CI caught this as a panic on exit).
#[test]
fn the_startup_read_can_land_after_the_session_closed() {
    let fixture = fixture();
    let file = fixture.crashed_draft();
    let mut editor = Editor::new_in(Buffer::from_text(""), fixture.cwd.clone());
    editor.world.state_dir = Some(fixture.state.clone());
    editor.recovery_read_prior();
    editor.feed_text(":q\r");
    assert!(editor.should_quit());
    editor.wait_io().unwrap();
    let labels = fixture.stored_labels();
    assert_eq!(
        labels,
        vec![file.display().to_string()],
        "the draft survives"
    );
}
