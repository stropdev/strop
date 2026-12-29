//! A picker landing, not a server reply or a queued open, owns the bracket keys.
use super::*;
use crate::editor::{test_support::PATIENCE, DocumentDiagnostics};
use strop_lsp::{LocKind, ServerLocation};

fn locations(e: &mut Editor, kind: LocKind, rows: &[(&Path, usize, usize)]) {
    let context = arm(e, 1, RequestKind::Locations(kind), PositionEncoding::Utf16);
    e.handle_lsp_event(LspEvent::Locations {
        context,
        kind,
        items: rows
            .iter()
            .map(|(path, line, col)| ServerLocation {
                doc: diag_key(path),
                position: ServerPosition {
                    line: LineIndex::new(*line),
                    column: ServerColumn::new(*col),
                },
            })
            .collect(),
        sources: Vec::new(),
    });
    e.wait_picker();
}

fn problems(e: &mut Editor, places: &[(usize, usize, &str)]) {
    e.record_diagnostics(
        e.current(),
        DocumentDiagnostics {
            revision: e.buf().revision(),
            items: places
                .iter()
                .map(|&(line, col, message)| ResolvedDiag {
                    line: LineIndex::new(line),
                    col: ByteColumn::new(col),
                    end_line: LineIndex::new(line),
                    end_col: ByteColumn::new(col + 1),
                    severity: Severity::Error,
                    message: message.into(),
                })
                .collect(),
        },
    );
}

#[test]
fn diagnostics_keep_the_filtered_order_and_byte_columns_despite_new_reports() {
    let mut e = editor("needle\na😀z\nlast\n");
    e.feed_text("/needle<cr>");
    problems(
        &mut e,
        &[
            (0, 1, "keep"),
            (0, 2, "hidden"),
            (1, 5, "keep"),
            (2, 2, "keep"),
        ],
    );
    e.feed_text(" d");
    e.paste_bracketed("text:keep");
    e.wait_picker();
    e.feed(Key::Down);
    problems(&mut e, &[(0, 3, "new")]);
    e.feed(Key::Alt('v'));
    assert_eq!(e.panes().len(), 2, "{}", e.message());
    assert_eq!(e.message(), "hit 2 of 3");
    assert_eq!(e.head(), e.buf().line_start(1) + 5);
    problems(&mut e, &[]);
    e.feed_text("]q");
    assert_eq!(e.message(), "hit 3 of 3");
    assert_eq!(e.head(), e.buf().line_start(2) + 2);
    e.feed_text("[q[q");
    assert_eq!(e.head(), 1);
    assert_eq!(e.message(), "hit 1 of 3");
    assert_eq!(e.register(Some('/')).text, "needle");
    e.feed_text(":cnext<cr>");
    assert!(e.message().contains("nothing collected yet"));
}

#[test]
fn diagnostics_skip_lost_columns_and_the_phantom_line_in_both_directions() {
    let mut e = editor("first\nlong\nlast\ngone\n");
    problems(
        &mut e,
        &[(0, 1, "a"), (1, 3, "b"), (2, 2, "c"), (3, 0, "d")],
    );
    e.open_diagnostics_picker();
    e.wait_picker();
    e.feed(Key::Enter);
    e.replace_system(e.current(), "first\nx\nlast\n").unwrap();
    e.feed_text("]q");
    assert_eq!(e.message(), "hit 3 of 4");
    let last = e.buf().line_start(2) + 2;
    assert_eq!(e.head(), last);
    e.feed_text("]q");
    assert_eq!((e.head(), e.message()), (last, "last hit"));
    e.feed_text("[q");
    assert_eq!((e.head(), e.message()), (1, "hit 1 of 4"));
}

#[test]
fn reference_steps_cross_projects_and_skip_failed_reads_and_invalid_utf16_places() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first.txt");
    let missing = dir.path().join("missing.txt");
    let short = dir.path().join("short.txt");
    let last = dir.path().join("last.txt");
    std::fs::write(&first, "first\n").unwrap();
    std::fs::write(&short, "a😀z\n").unwrap();
    std::fs::write(&last, "last\na😀z\n").unwrap();
    let mut e = editor("needle\n");
    e.feed_text("/needle<cr>");
    locations(
        &mut e,
        LocKind::References,
        &[
            (&first, 0, 1),
            (&missing, 0, 0),
            (&short, 1, 0),
            (&short, 0, 2),
            (&last, 1, 3),
        ],
    );
    e.feed(Key::Enter);
    e.wait_io().unwrap();
    assert_eq!(e.message(), "hit 1 of 5");
    let start = e.current();
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("last.txt"), "wrong project\n").unwrap();
    e.world.cwd = other.path().to_owned();
    e.select_root(diag_key(other.path())).unwrap();
    e.feed_text("]q");
    e.wait_io().unwrap();
    assert_eq!(e.message(), "hit 5 of 5");
    assert_eq!(e.buf().path.as_ref(), Some(&last));
    assert_eq!(e.head(), e.buf().line_start(1) + 5);
    assert!(e.buf().readonly, "the original server's root still applies");
    assert_eq!(
        crate::editor::paint_view::echo_view(&e).unwrap().second,
        Some("readonly — outside workspace (:set noro to edit)")
    );
    assert_eq!(
        e.world.docs.len(),
        3,
        "no missing or stale document admitted"
    );
    assert_eq!(e.register(Some('/')).text, "needle");
    e.feed_text("[q");
    e.wait_io().unwrap();
    assert_eq!((e.current(), e.head()), (start, 1));
    assert_eq!(e.message(), "hit 1 of 5");
}

#[test]
fn cancelled_or_stale_reference_opens_cannot_split_or_replace_the_diagnostic_walk() {
    for failure in ["cancel", "new request", "missing", "bad line"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("target.txt");
        if failure != "missing" {
            std::fs::write(&path, "text\n").unwrap();
        }
        let mut e = editor("abc\n");
        let origin = e.current();
        problems(&mut e, &[(0, 1, "one"), (0, 2, "two")]);
        e.open_diagnostics_picker();
        e.wait_picker();
        e.feed(Key::Enter);
        let line = usize::from(failure == "bad line");
        locations(
            &mut e,
            LocKind::References,
            &[(&path, line, 0), (&path, 0, 1)],
        );
        e.feed(Key::Alt('s'));
        let event = e.recv_io(PATIENCE).unwrap();
        match failure {
            "cancel" => e.feed(Key::Esc),
            "new request" => {
                arm(&mut e, 2, RequestKind::Goto, PositionEncoding::Utf8);
            }
            _ => {}
        }
        e.handle_io(event);
        assert_eq!((e.panes().len(), e.world.docs.len()), (1, 1), "{failure}");
        assert_eq!((e.current(), e.head()), (origin, 1));
        e.feed_text("]q");
        assert_eq!((e.head(), e.message()), (2, "hit 2 of 2"), "{failure}");
    }
}

#[test]
fn a_cancelled_missing_step_does_not_resume_or_publish_the_next_hit() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.txt");
    let mut e = editor("abc\n");
    let origin = e.buf().path.clone().unwrap();
    locations(
        &mut e,
        LocKind::References,
        &[(&origin, 0, 0), (&missing, 0, 0), (&origin, 0, 2)],
    );
    e.feed(Key::Enter);
    e.feed_text("]q");
    let event = e.recv_io(PATIENCE).unwrap();
    e.feed(Key::Esc);
    e.handle_io(event);
    assert_eq!(e.head(), 0);
    e.feed_text("]q");
    e.wait_io().unwrap();
    assert_eq!((e.head(), e.message()), (2, "hit 3 of 3"));
}

#[test]
fn a_different_location_command_does_not_replace_the_reference_walk() {
    let mut e = editor("abc\n");
    let origin = e.buf().path.clone().unwrap();
    locations(
        &mut e,
        LocKind::References,
        &[(&origin, 0, 0), (&origin, 0, 2)],
    );
    e.feed(Key::Enter);
    locations(
        &mut e,
        LocKind::Implementation,
        &[(&origin, 0, 1), (&origin, 0, 0)],
    );
    e.feed(Key::Enter);
    assert_eq!(e.head(), 1);
    e.feed_text("]q");
    assert_eq!((e.head(), e.message()), (2, "hit 2 of 2"));
}
