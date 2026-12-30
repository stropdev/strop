use super::*;
use crate::editor::Editor;

fn buffers() -> (Editor, DocumentId, DocumentId) {
    let mut editor = Editor::new(Buffer::from_text(&"abcdefghij\n".repeat(100)));
    let a = editor.current();
    let b = editor
        .world
        .docs
        .try_insert(Document::new(Buffer::from_text("other\n")))
        .unwrap();
    (editor, a, b)
}

#[test]
fn alternate_restores_the_whole_view_without_walking_jump_history() {
    let (mut e, a, b) = buffers();
    e.scroll_to_cursor(20);
    e.feed_text("60G");
    let at = e.buf().line_start(59);
    assert_eq!(e.head(), at);
    e.view_mut().view_top = 53;
    e.view_mut().hscroll = DisplayColumn::new(3);
    e.sels_mut().stretch_primary(at + 6, at + 3);
    e.sels_mut()
        .set_extra_selections([Selection { anchor: 5, head: 8 }]);
    let expected = e.jump_record();
    e.switch_to(b);
    e.feed_text("<c-^>");
    assert_eq!(e.current(), a);
    assert_eq!(e.jump_record(), expected);
    assert!(e.view().jumps.position.is_none());
}

#[test]
fn panes_keep_independent_places_and_a_new_pane_uses_the_last_one() {
    let (mut e, a, b) = buffers();
    e.feed_text("60G");
    e.split_document(true, a);
    e.feed_text("20G");
    e.switch_to(b);
    e.focus_pane(0);
    e.switch_to(b);
    e.focus_pane(1);
    e.switch_to(a);
    assert_eq!(e.buf().line_of(e.head()), 19);
    e.feed_text("30G:q<cr>");
    assert_eq!(e.world.windows.panes.len(), 1);
    e.split_document(true, a);
    assert_eq!(e.buf().line_of(e.head()), 29);
    e.focus_pane(0);
    e.switch_to(a);
    assert_eq!(e.buf().line_of(e.head()), 59);
}

#[test]
fn remembered_offsets_survive_edits_switches_and_shorter_unicode_reloads() {
    let (mut e, a, b) = buffers();
    e.split_document(false, a);
    e.feed_text("60Gll");
    e.switch_to(b);
    e.focus_pane(0);
    e.feed_text("ggOnew<esc>");
    assert_eq!(
        e.doc(a).last_view.as_ref().unwrap().offset,
        e.buf().line_start(60) + 2
    );
    let mut seed = 17u64;
    for _ in 0..128 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        match seed % 5 {
            0 => e.feed_text("ggOété<esc>"),
            1 => e.feed_text("Gdd"),
            2 => e.switch_to(if e.current() == a { b } else { a }),
            3 => e.focus_pane(1 - e.world.windows.active_pane),
            _ => {
                let text = "界é\n".repeat((seed % 8) as usize);
                e.publish_source_snapshot(a, Document::new(Buffer::from_text(&text)))
                    .unwrap();
            }
        }
        for record in e.world.windows.panes.iter().flat_map(|p| &p.seen).chain(
            e.world
                .docs
                .iter()
                .filter_map(|(_, d)| d.last_view.as_ref()),
        ) {
            assert!(
                record.valid_for(e.doc(record.document).buf()),
                "{seed}: {record:?}"
            );
        }
    }
}

#[test]
fn explicit_target_drops_the_old_selection_and_a_delete_forgets_it() {
    let (mut e, a, b) = buffers();
    e.sels_mut().plant_extra(5);
    e.switch_to(b);
    e.jump_land(a, 7);
    assert_eq!(e.head(), 7);
    assert!(e.extra_selections().is_empty());
    e.switch_to(b);
    e.feed_text(":bd 1<cr>");
    assert!(e.world.docs.get(a).is_none());
    assert!(!e.view().seen.iter().any(|record| record.document == a));
}

#[test]
fn eviction_preserves_the_document_fallback() {
    let (mut e, a, b) = buffers();
    e.feed_text("60G");
    e.switch_to(b);
    for _ in 0..SEEN_CAP {
        let id = e
            .world
            .docs
            .try_insert(Document::new(Buffer::from_text("new")))
            .unwrap();
        e.switch_to(id);
    }
    assert_eq!(e.view().seen.len(), SEEN_CAP);
    assert!(!e.view().seen.iter().any(|r| r.document == a));
    e.switch_to(a);
    assert_eq!(e.buf().line_of(e.head()), 59);
}
