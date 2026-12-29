//! The small cards paint from hand-built values: no `Editor` is built.

use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_engine::view::{BlameView, DraftComparison, RecoveryOffer};

use crate::tokens;

fn paint(draw: impl FnOnce(&mut ratatui::Frame)) -> String {
    paint_at(70, 20, draw)
}

fn paint_at(cols: u16, rows: u16, draw: impl FnOnce(&mut ratatui::Frame)) -> String {
    let mut terminal = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    terminal.draw(draw).unwrap();
    crate::grid_text(terminal.backend().buffer(), rows)
}

#[test]
fn recovery_card_shows_the_draft_age_line_counts_warning_and_four_answers() {
    let t = tokens();
    let offer = RecoveryOffer {
        path: "src/main.rs".to_owned(),
        saved: "3m ago".to_owned(),
        comparison: DraftComparison::Lines {
            added: 12,
            removed: 3,
        },
        source_changed: true,
    };
    for cols in [48, 80, 100] {
        let text = paint_at(cols, 12, |frame| {
            crate::recovery_card::render(Some(&offer), &t, frame)
        });
        for part in [
            "recovery draft",
            "src/main.rs",
            "saved 3m ago",
            "lines vs file: +12 -3",
            "file changed on disk",
            "r   recover",
            "o   open the file read-only",
            "d   delete the draft",
            "e esc   edit anyway",
        ] {
            assert!(text.contains(part), "{part:?} at {cols} columns in\n{text}");
        }
        assert_eq!(text.matches("edit anyway").count(), 1, "{text}");
        assert_eq!(text.matches("esc").count(), 1, "{text}");
    }
}

#[test]
fn recovery_card_distinguishes_a_missing_comparison_from_zero_edits() {
    let t = tokens();
    for (comparison, label) in [
        (DraftComparison::Pending, "comparison pending"),
        (DraftComparison::Unavailable, "comparison unavailable"),
        (
            DraftComparison::Lines {
                added: 0,
                removed: 0,
            },
            "lines vs file: +0 -0",
        ),
    ] {
        let offer = RecoveryOffer {
            path: "src/main.rs".to_owned(),
            saved: "just now".to_owned(),
            comparison,
            source_changed: false,
        };
        let text = paint_at(48, 12, |frame| {
            crate::recovery_card::render(Some(&offer), &t, frame)
        });
        assert!(
            text.contains("saved just now") && text.contains(label),
            "{text}"
        );
        assert_eq!(
            text.contains("+0 -0"),
            matches!(comparison, DraftComparison::Lines { .. }),
            "{text}"
        );
        assert!(!text.contains("changed on disk"), "{text}");
    }
}

#[test]
fn narrow_recovery_card_keeps_the_filename_and_never_cuts_a_count() {
    let t = tokens();
    let mut offer = RecoveryOffer {
        path: "a/very/long/directory/src/main.rs".to_owned(),
        saved: "3m ago".to_owned(),
        comparison: DraftComparison::Lines {
            added: 1234,
            removed: 567,
        },
        source_changed: true,
    };
    let render = |offer: &RecoveryOffer| {
        paint_at(24, 12, |frame| {
            crate::recovery_card::render(Some(offer), &t, frame)
        })
    };
    let text = render(&offer);
    for part in [
        "src/main.rs",
        "+1234 -567",
        "changed on disk",
        "e esc edit anyway",
    ] {
        assert!(text.contains(part), "{part:?} in\n{text}");
    }
    offer.comparison = DraftComparison::Lines {
        added: 123_456_789,
        removed: 987_654_321,
    };
    let text = render(&offer);
    assert!(
        text.contains("too wide") && !text.contains("+123"),
        "{text}"
    );
}

#[test]
fn the_cards_paint_from_values_without_an_editor() {
    let t = tokens();
    let blame = BlameView {
        short_sha: "abc1234".to_owned(),
        author: "Ada".to_owned(),
        age: "2 days".to_owned(),
        summary: "Fix the thing".to_owned(),
        line: 12,
        uncommitted: false,
    };
    let text = paint(|frame| crate::blame_card::render_blame_card(Some(&blame), &t, frame));
    for part in ["blame · line 12", "abc1234", "Ada · 2 days ago", "dive"] {
        assert!(text.contains(part), "{part:?} in\n{text}");
    }
    let uncommitted = BlameView {
        uncommitted: true,
        ..blame
    };
    let text = paint(|frame| crate::blame_card::render_blame_card(Some(&uncommitted), &t, frame));
    assert!(!text.contains("dive"), "{text}");

    let card = strop_engine::view::UnderCard {
        content: strop_engine::view::DocumentationView {
            text: "fn main()".into(),
            spans: vec![],
            truncated: false,
        },
        signature_end: Some(9),
    };
    let text = paint(|frame| {
        crate::hover_card::render(Some(&card), &t, frame, frame.area(), Some((4, 2)))
    });
    assert!(
        text.contains("open as a page") && text.contains("fn main()"),
        "{text}"
    );
    assert!(
        text.lines().filter(|l| l.contains('─')).count() == 1,
        "top hairline only; signature alone has no body divider: {text}"
    );

    let welcome = strop_engine::view::WelcomeView {
        version: "0.83.0",
        git_summary: None,
        last_here: None,
    };
    let text = paint(|frame| crate::welcome::render(Some(&welcome), &t, frame, frame.area()));
    assert!(
        text.contains("Nothing to configure") && text.contains(":q"),
        "{text}"
    );
    assert!(
        paint(|frame| crate::welcome::render(None, &t, frame, frame.area()))
            .trim()
            .is_empty()
    );
}
