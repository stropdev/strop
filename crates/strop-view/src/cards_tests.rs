//! The small cards paint from hand-built values: no `Editor` is built.

use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_paint::BlameView;
use strop_paint::RecoveryOffer;

use crate::tokens;

fn paint(draw: impl FnOnce(&mut ratatui::Frame)) -> String {
    let mut terminal = Terminal::new(TestBackend::new(70, 20)).unwrap();
    terminal.draw(draw).unwrap();
    crate::grid_text(terminal.backend().buffer(), 20)
}

#[test]
fn the_cards_paint_from_values_without_an_editor() {
    let t = tokens();
    let offer = RecoveryOffer {
        path: "src/main.rs".to_owned(),
        revision: 7,
        bytes: 120,
        captured_ms: 0,
        source_changed: true,
    };
    let text = paint(|frame| crate::recovery_card::render(Some(&offer), &t, frame));
    for part in [
        "recovery draft",
        "src/main.rs",
        "r7 · 120 B",
        "the file changed on disk",
        "recover the draft",
    ] {
        assert!(text.contains(part), "{part:?} in\n{text}");
    }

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

    let card = strop_paint::UnderCard {
        content: strop_paint::DocumentationView {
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
    assert!(!text.contains('─'), "a signature alone has no rule");

    let text = paint(|frame| crate::render_welcome(true, &t, frame));
    assert!(text.contains("Nothing to configure"), "{text}");
    assert!(paint(|frame| crate::render_welcome(false, &t, frame))
        .trim()
        .is_empty());
}
