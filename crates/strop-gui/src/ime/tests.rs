use super::*;
use crate::keys::Keys;
use gpui::{KeyDownEvent, Keystroke};
use strop_bridge::input::Input;

fn focus(pane: u32, revision: u64) -> Focus {
    Focus {
        pane,
        document: 1,
        revision,
    }
}
/// An IME that has seen a frame in pane 1 that takes text.
fn ime() -> Ime {
    let mut ime = Ime::default();
    ime.frame(focus(1, 1), Some((3, 2)), true);
    ime
}
fn down(key: &str, prefer: bool) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke {
            key: key.into(),
            modifiers: Default::default(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: prefer,
    }
}
#[test]
fn preedit_then_commit_is_one_text() {
    let mut ime = ime();
    ime.preedit("に");
    assert_eq!(ime.preedit_text(), Some("に"));
    ime.preedit("にほ");
    ime.preedit("にほん");
    assert_eq!(ime.commit("日本"), Commit::Text("日本".into()));
    assert_eq!(ime.preedit_text(), None);
    assert_eq!(ime.commit(""), Commit::Nothing, "nothing is left to commit");
}
#[test]
fn an_update_replaces_the_preedit_and_marks_all_of_it() {
    let mut ime = ime();
    ime.preedit("ㅎ");
    ime.preedit("하");
    assert_eq!(ime.preedit_text(), Some("하"));
    assert_eq!(ime.marked_range(), Some(0..1));
    ime.preedit("😀a");
    assert_eq!(ime.marked_range(), Some(0..3), "UTF-16 units");
}
#[test]
fn cancel_sends_nothing_by_either_route() {
    // Empty preedit (CompStr cleared) and the lparam == 0 empty commit.
    let mut ime = ime();
    ime.preedit("か");
    ime.preedit("");
    assert_eq!(ime.preedit_text(), None);
    assert_eq!(ime.commit(""), Commit::Nothing);
    ime.preedit("か");
    assert_eq!(ime.commit(""), Commit::Nothing);
    assert_eq!(ime.preedit_text(), None);
    // A cancelled composition does not make the next commit stale.
    assert_eq!(ime.commit("x"), Commit::Plain("x".into()));
}
#[test]
fn a_focus_change_mid_composition_drops_it() {
    for (focus, cursor, text_input) in [
        (focus(2, 1), Some((3, 2)), true),
        (
            Focus {
                document: 9,
                ..focus(1, 1)
            },
            Some((3, 2)),
            true,
        ),
        (focus(1, 2), Some((3, 2)), true),
        (focus(1, 1), Some((4, 2)), true),
        (focus(1, 1), None, true),
        (focus(1, 1), Some((3, 2)), false),
    ] {
        let mut ime = ime();
        ime.preedit("あ");
        assert!(ime.frame(focus, cursor, text_input));
        assert_eq!(ime.preedit_text(), None);
        assert_eq!(ime.marked_range(), None);
    }
}
#[test]
fn a_frame_with_the_same_context_keeps_the_composition() {
    let mut ime = ime();
    ime.preedit("あ");
    assert!(!ime.frame(focus(1, 1), Some((3, 2)), true));
    assert_eq!(ime.preedit_text(), Some("あ"));
}
#[test]
fn a_commit_after_the_focus_revision_changed_is_refused() {
    let mut ime = ime();
    ime.preedit("あ");
    ime.frame(focus(2, 1), Some((3, 2)), true);
    assert_eq!(ime.commit("あ"), Commit::Nothing);
    // Refused once: the next commit is not.
    assert_eq!(ime.commit("b"), Commit::Plain("b".into()));
}
#[test]
fn a_composition_dropped_for_focus_ends_with_the_ime_cancel_and_can_restart_in_the_new_pane() {
    let mut ime = ime();
    ime.preedit("あ");
    ime.frame(focus(2, 1), Some((0, 0)), true);
    ime.preedit("い");
    assert_eq!(ime.preedit_text(), Some("い"), "a new composition");
    assert_eq!(ime.commit("い"), Commit::Text("い".into()));
    ime.preedit("あ");
    ime.frame(focus(1, 1), Some((0, 0)), true);
    assert_eq!(ime.commit(""), Commit::Nothing);
    assert_eq!(ime.commit("z"), Commit::Plain("z".into()));
}
#[test]
fn nothing_composes_while_the_frame_takes_no_text() {
    let mut ime = Ime::default();
    assert!(!ime.enabled(), "no frame yet");
    ime.preedit("あ");
    assert_eq!(ime.preedit_text(), None);
    assert_eq!(ime.commit("あ"), Commit::Nothing);
    ime.frame(focus(1, 1), Some((0, 0)), false);
    assert!(!ime.enabled());
    ime.preedit("あ");
    assert_eq!(ime.preedit_text(), None);
    assert_eq!(ime.commit("あ"), Commit::Nothing);
    ime.frame(focus(1, 1), Some((0, 0)), true);
    assert!(ime.enabled());
}
#[test]
fn disabling_the_ime_refuses_the_commit_windows_forces() {
    // GPUI completes the composition when the IME is switched off.
    let mut ime = ime();
    ime.preedit("かな");
    ime.frame(focus(1, 1), Some((3, 2)), false);
    assert_eq!(ime.commit("かな"), Commit::Nothing);
}
#[test]
fn a_key_or_paste_during_composition_cancels_it() {
    let mut ime = ime();
    ime.preedit("あ");
    ime.key_down();
    assert_eq!(ime.preedit_text(), None);
    assert_eq!(ime.commit("あ"), Commit::Nothing);
    ime.preedit("あ");
    ime.interrupt();
    assert_eq!(ime.commit("あ"), Commit::Nothing);
}
#[test]
fn a_key_down_ends_a_dropped_composition_that_never_finished() {
    let mut ime = ime();
    ime.preedit("あ");
    ime.frame(focus(2, 1), Some((3, 2)), true);
    ime.key_down();
    assert_eq!(ime.commit("c"), Commit::Plain("c".into()));
}
#[test]
fn the_emoji_panel_commit_is_one_text() {
    let mut ime = ime();
    let mut keys = Keys::default();
    // Win+. produces no preedit: one commit of a ZWJ sequence.
    let Commit::Plain(text) = ime.commit("👩\u{200d}💻") else {
        panic!("a plain commit")
    };
    assert_eq!(keys.commit(&text), Some(Input::Text("👩\u{200d}💻".into())));
    // Even a single-scalar emoji is text when no key-down is waiting for it.
    let Commit::Plain(text) = ime.commit("😀") else {
        panic!("a plain commit")
    };
    assert_eq!(keys.commit(&text), Some(Input::Text("😀".into())));
}
#[test]
fn dead_key_composition_does_not_touch_the_ime_and_still_works() {
    let mut ime = ime();
    let mut keys = Keys::default();
    let (dead, e) = (down("^", true), down("e", false));
    assert_eq!(keys.down(&dead), None);
    ime.key_down();
    assert_eq!(keys.down(&e), None);
    ime.key_down();
    // GPUI delivers the composed character with no preedit.
    assert_eq!(ime.preedit_text(), None);
    let Commit::Plain(text) = ime.commit("ê") else {
        panic!("a plain commit")
    };
    assert_eq!(keys.commit(&text), Some(Input::Text("ê".into())));
}
