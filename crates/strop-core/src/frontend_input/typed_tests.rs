//! What a key types (#433). The domain is small enough to walk whole, so these
//! hold for every Unicode scalar, not for a sample.
use super::*;

fn typed(ch: char, shift: bool, caps: bool) -> char {
    let mut event = KeyEvent::press(KeyCode::Char(ch));
    event.modifiers.shift = shift;
    event.state.caps_lock = caps;
    event.typed().unwrap()
}

#[test]
fn caps_lock_types_the_other_case_and_leaves_the_rest() {
    for (ch, shift, caps, want) in [
        ('a', false, true, 'A'),
        ('a', true, true, 'a'),
        // the terminal already resolved Shift: `CSI 97:65;66u`
        ('A', false, true, 'a'),
        ('a', true, false, 'A'),
        ('\u{e4}', false, true, '\u{c4}'),
        ('\u{44f}', false, true, '\u{42f}'),
        ('1', false, true, '1'),
        (':', false, true, ':'),
        ('\u{df}', false, true, '\u{df}'),
        ('\u{4e2d}', false, true, '\u{4e2d}'),
    ] {
        assert_eq!(
            typed(ch, shift, caps),
            want,
            "{ch:?} shift={shift} caps={caps}"
        );
    }
}

#[test]
fn for_every_scalar_caps_lock_is_a_case_change_that_undoes_itself() {
    for ch in '\0'..=char::MAX {
        assert_eq!(typed(ch, false, false), ch);
        let flipped = typed(ch, false, true);
        assert_eq!(typed(flipped, false, true), ch, "{ch:?}");
        if ch.is_ascii_alphabetic() {
            assert_ne!(flipped, ch);
        }
        if !ch.is_alphabetic() && !ch.is_uppercase() && !ch.is_lowercase() {
            // letter-like symbols (circled letters) do have cases
            assert_eq!(flipped, ch, "{ch:?} has no case to flip");
        }
        if flipped != ch && ch.is_lowercase() {
            assert_eq!(
                typed(ch, true, true),
                ch,
                "Shift and Caps Lock cancel for {ch:?}"
            );
        }
    }
}

#[test]
fn a_chord_or_a_key_without_a_character_ignores_caps_lock() {
    let chord = |hold: fn(&mut Modifiers)| {
        let mut event = KeyEvent::press(KeyCode::Char('a'));
        event.state.caps_lock = true;
        hold(&mut event.modifiers);
        event.typed()
    };
    assert_eq!(chord(|held| held.control = true), Some('a'));
    assert_eq!(chord(|held| held.alt = true), Some('a'));
    assert_eq!(chord(|held| held.super_key = true), Some('a'));
    assert_eq!(chord(|held| held.hyper = true), Some('a'));
    assert_eq!(chord(|held| held.meta = true), Some('a'));
    assert_eq!(KeyEvent::press(KeyCode::Enter).typed(), None);
}
