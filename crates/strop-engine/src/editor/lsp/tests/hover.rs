use super::*;
use strop_lsp::protocol::HoverSource;

fn request(e: &mut Editor, id: u64, markdown: &str) {
    let context = arm(e, id, RequestKind::Hover, PositionEncoding::Utf8);
    e.handle_app_event(Completion::Lsp(LspEvent::HoverText {
        context,
        text: HoverSource {
            page: markdown.to_owned(),
            markdown: Some(markdown.to_owned()),
        },
    }));
}

#[test]
fn empty_hover_is_silent_and_does_not_consume_the_next_key() {
    let mut e = editor("abc");
    for source in ["", " \n", "```rust\n```"] {
        request(&mut e, 1, source);
        e.wait_analysis();
        assert!(e.hover_card().is_none());
        assert!(e.lsp_state.hover.is_none());
        assert!(e.world.message.is_empty(), "{}", e.world.message);
    }
    e.feed_text("ix");
    assert_eq!(e.buf().text().to_string(), "xabc");
}

#[test]
fn a_prepared_answer_already_in_the_queue_cannot_undo_a_dismissal() {
    let mut e = editor("abc");
    request(&mut e, 1, "stale");
    let first = e.lsp_state.preparing_hover.clone().unwrap();
    let delivery = e
        .scheduler
        .recv_matching(std::time::Duration::from_secs(5), |d| {
            matches!(
                d,
                crate::effect::Delivery::Engine(crate::editor::events::EngineEvent::Analysis(
                    crate::editor::analysis::AnalysisEvent::Hover(_)
                ))
            )
        })
        .unwrap();
    e.feed_text("l");
    request(&mut e, 2, "fresh");
    let second = e.lsp_state.preparing_hover.clone().unwrap();
    e.handle_delivery(delivery);
    assert!(e.scheduler.table.get(first.request).is_none());
    assert_eq!(e.lsp_state.preparing_hover.as_ref(), Some(&second));
    assert!(e.hover_card().is_none());
    e.wait_analysis();
    assert_eq!(e.hover_card(), Some("fresh"));
    assert!(e.scheduler.table.get(second.request).is_none());
}

#[test]
fn markup_is_for_the_overlay_but_enter_opens_the_original_page() {
    let mut e = editor("abc");
    let page =
        "```rust\nfn café() {}\n```\n\n# Examples\n\n- Use `café()` here.\n\n<b>literal HTML</b>";
    request(&mut e, 1, page);
    e.wait_analysis();
    let card = &e.lsp_state.hover_card.as_ref().unwrap().under;
    assert_eq!(card.signature_end, Some("fn café() {}\n".len()));
    let body = &card.content.text;
    assert!(body.contains("• Use café() here."), "{body}");
    assert!(body.contains("<b>literal HTML</b>"));
    assert!(!body.contains(['`', '#']));
    assert!(card
        .content
        .spans
        .iter()
        .any(|s| &body[s.start..s.end] == "fn"));
    e.feed(Key::Enter);
    assert_eq!(e.buf().text().to_string(), page);
    assert!(e.hover_card().is_none());
}
