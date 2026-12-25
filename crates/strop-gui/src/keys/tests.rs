use super::*;
use serde::Deserialize;
#[derive(Deserialize)]
struct Entry {
    key: String,
    mods: Vec<String>,
    commit: Option<String>,
    event: KeyEvent,
}
fn down(key: &str, mods: gpui::Modifiers, prefer: bool, held: bool) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke {
            key: key.into(),
            modifiers: mods,
            key_char: Some("not the committed character".into()),
        },
        is_held: held,
        prefer_character_input: prefer,
    }
}
#[test]
fn window_matches_the_shared_kitty_key_table_once_per_key() {
    let rows: Vec<Entry> = serde_json::from_str(include_str!("../../tests/keys.json")).unwrap();
    for row in rows {
        let mut keys = Keys::default();
        let has = |s: &str| row.mods.iter().any(|m| m == s);
        let mods = gpui::Modifiers {
            control: has("control"),
            alt: has("alt"),
            shift: has("shift"),
            ..Default::default()
        };
        let event = down(&row.key, mods, mods.control && mods.alt, false);
        let delivered: Vec<_> = keys
            .down(&event)
            .into_iter()
            .chain(row.commit.as_deref().and_then(|text| keys.commit(text)))
            .collect();
        assert_eq!(delivered, [Input::Key(row.event)], "{}", row.key);
        assert_eq!(
            keys.up(&event.keystroke),
            Some(Input::Key(KeyEvent {
                kind: KeyKind::Release,
                ..row.event
            }))
        );
    }
}
#[test]
fn caps_lock_uses_the_case_windows_committed_even_with_shift() {
    for (key, shift, committed) in [
        ("a", false, 'A'),
        ("a", true, 'a'),
        ("ä", false, 'Ä'),
        ("1", false, '1'),
    ] {
        let mut keys = Keys::default();
        let mods = gpui::Modifiers {
            shift,
            ..Default::default()
        };
        let event = down(key, mods, false, false);
        assert_eq!(keys.down(&event), None);
        // Windows already applied Caps Lock and Shift. Neither should be applied again.
        let expected = |kind| {
            Some(Input::Key(KeyEvent {
                code: Code::Char(committed),
                kind,
                modifiers: Default::default(),
                state: Default::default(),
            }))
        };
        assert_eq!(
            keys.commit(&committed.to_string()),
            expected(KeyKind::Press)
        );
        assert_eq!(keys.up(&event.keystroke), expected(KeyKind::Release));
    }
}
#[test]
fn press_repeat_release_and_modifier_only() {
    let mut keys = Keys::default();
    let shift = down(
        "shift",
        gpui::Modifiers {
            shift: true,
            ..Default::default()
        },
        false,
        false,
    );
    assert_eq!(keys.down(&shift), None);
    assert_eq!(keys.up(&shift.keystroke), None);
    let mut a = down("a", Default::default(), false, false);
    for kind in [KeyKind::Press, KeyKind::Repeat] {
        a.is_held = kind == KeyKind::Repeat;
        assert_eq!(keys.down(&a), None);
        assert!(
            matches!(keys.commit("a"),Some(Input::Key(k)) if k.kind==kind && k.code==Code::Char('a'))
        )
    }
    assert!(
        matches!(keys.up(&a.keystroke),Some(Input::Key(k)) if k.kind==KeyKind::Release && k.code==Code::Char('a'))
    );
}
#[test]
fn deactivation_releases_each_held_key_once_and_late_key_ups_send_nothing() {
    let mut keys = Keys::default();
    let a = down("a", Default::default(), false, false);
    assert_eq!(keys.down(&a), None);
    let Some(Input::Key(a_press)) = keys.commit("a") else {
        panic!("a commits as a key press")
    };
    let right = down("right", Default::default(), false, false);
    let Some(Input::Key(right_press)) = keys.down(&right) else {
        panic!("right is a key press")
    };
    let released: Vec<_> = keys.deactivate().collect();
    assert_eq!(released.len(), 2);
    for press in [a_press, right_press] {
        let release = Input::Key(KeyEvent {
            kind: KeyKind::Release,
            ..press
        });
        assert_eq!(released.iter().filter(|r| **r == release).count(), 1);
    }
    // Windows delivers the key-ups after the window lost focus.
    assert_eq!(keys.up(&a.keystroke), None);
    assert_eq!(keys.up(&right.keystroke), None);
    assert_eq!(keys.deactivate().count(), 0);
}
#[test]
fn composed_and_multiple_commits_are_text_not_physical_keys() {
    let mut keys = Keys::default();
    let dead = down("^", Default::default(), true, false);
    assert_eq!(keys.down(&dead), None);
    assert_eq!(keys.up(&dead.keystroke), None);
    let e = down("e", Default::default(), false, false);
    assert_eq!(keys.down(&e), None);
    assert_eq!(keys.commit("ê"), Some(Input::Text("ê".into())));
    assert_eq!(keys.up(&e.keystroke), None);
    assert_eq!(keys.down(&e), None);
    assert_eq!(keys.commit("two"), Some(Input::Text("two".into())));
    assert_eq!(keys.up(&e.keystroke), None);
}
#[test]
fn window_chords_are_reserved_and_not_bridge_input() {
    let alt = gpui::Modifiers {
        alt: true,
        ..Default::default()
    };
    for key in ["f4", "space"] {
        for prefer in [false, true] {
            let mut keys = Keys::default();
            let event = down(key, alt, prefer, false);
            assert!(reserved(&event.keystroke), "{key}");
            assert_eq!(keys.down(&event), None, "{key}");
            assert_eq!(keys.commit(" "), Some(Input::Text(" ".into())), "{key}");
            assert_eq!(keys.up(&event.keystroke), None, "{key}");
        }
    }
    let other = |key, mods| reserved(&down(key, mods, false, false).keystroke);
    assert!(!other("f4", Default::default()));
    assert!(!other("a", alt));
    assert!(!other("f5", alt));
    assert!(!other(
        "f4",
        gpui::Modifiers {
            alt: true,
            control: true,
            ..Default::default()
        }
    ));
    let mut keys = Keys::default();
    assert!(keys.down(&down("a", alt, false, false)).is_some());
}
fn key(input: Option<Input>) -> KeyEvent {
    match input {
        Some(Input::Key(k)) => k,
        other => panic!("expected a key event, got {other:?}"),
    }
}
fn is(event: KeyEvent, kind: KeyKind, c: char) -> bool {
    event.kind == kind && event.code == Code::Char(c)
}
#[test]
fn a_burst_of_key_downs_pairs_each_commit_with_its_own_key() {
    let mut keys = Keys::default();
    let a = down("a", Default::default(), false, false);
    let b = down("b", Default::default(), false, false);
    assert_eq!(keys.down(&a), None);
    assert_eq!(keys.down(&b), None);
    assert!(is(key(keys.commit("a")), KeyKind::Press, 'a'));
    assert!(is(key(keys.commit("b")), KeyKind::Press, 'b'));
    assert!(is(key(keys.up(&a.keystroke)), KeyKind::Release, 'a'));
    assert!(is(key(keys.up(&b.keystroke)), KeyKind::Release, 'b'));
    assert_eq!(keys.up(&a.keystroke), None);
}
#[test]
fn a_burst_keeps_each_keys_press_or_repeat_kind() {
    let mut keys = Keys::default();
    let a = down("a", Default::default(), false, true);
    let b = down("b", Default::default(), false, false);
    keys.down(&a);
    keys.down(&b);
    assert!(is(key(keys.commit("a")), KeyKind::Repeat, 'a'));
    assert!(is(key(keys.commit("b")), KeyKind::Press, 'b'));
}
#[test]
fn key_downs_beyond_the_queue_fall_back_to_text() {
    let mut keys = Keys::default();
    let names: Vec<String> = (0..=PENDING_CAP)
        .map(|i| ((b'a' + i as u8) as char).to_string())
        .collect();
    for n in &names {
        assert_eq!(keys.down(&down(n, Default::default(), false, false)), None);
    }
    for n in &names[..PENDING_CAP] {
        let c = n.chars().next().unwrap();
        assert!(is(key(keys.commit(n)), KeyKind::Press, c));
    }
    let last = &names[PENDING_CAP];
    assert_eq!(keys.commit(last), Some(Input::Text(last.clone())));
    assert_eq!(
        keys.up(&down(last, Default::default(), false, false).keystroke),
        None
    );
    assert!(
        keys.up(&down("a", Default::default(), false, false).keystroke)
            .is_some()
    );
}
#[test]
fn a_dead_key_inside_a_burst_composes_with_the_key_after_it() {
    let mut keys = Keys::default();
    let a = down("a", Default::default(), false, false);
    let dead = down("^", Default::default(), true, false);
    let e = down("e", Default::default(), false, false);
    let b = down("b", Default::default(), false, false);
    for ev in [&a, &dead, &e, &b] {
        assert_eq!(keys.down(ev), None);
    }
    assert!(is(key(keys.commit("a")), KeyKind::Press, 'a'));
    assert_eq!(keys.commit("ê"), Some(Input::Text("ê".into())));
    assert!(is(key(keys.commit("b")), KeyKind::Press, 'b'));
    assert_eq!(keys.up(&dead.keystroke), None);
    assert_eq!(keys.up(&e.keystroke), None);
    assert!(is(key(keys.up(&a.keystroke)), KeyKind::Release, 'a'));
    assert!(is(key(keys.up(&b.keystroke)), KeyKind::Release, 'b'));
}
#[test]
fn deactivation_clears_pending_key_downs() {
    let mut keys = Keys::default();
    let a = down("a", Default::default(), false, false);
    let b = down("b", Default::default(), false, false);
    keys.down(&a);
    keys.down(&b);
    assert_eq!(keys.deactivate().count(), 0);
    assert_eq!(keys.commit("a"), Some(Input::Text("a".into())));
    assert_eq!(keys.up(&a.keystroke), None);
    assert_eq!(keys.up(&b.keystroke), None);
}
#[test]
fn each_held_modifier_is_reported_as_its_own_and_only_its_own() {
    let on = |f: fn(&mut gpui::Modifiers)| {
        let mut m = gpui::Modifiers::default();
        f(&mut m);
        let mut keys = Keys::default();
        let e = key(keys.down(&down("a", m, false, false)));
        assert_eq!(e.code, Code::Char('a'));
        (
            e.modifiers.control,
            e.modifiers.alt,
            e.modifiers.shift,
            e.modifiers.super_key,
        )
    };
    assert_eq!(on(|m| m.control = true), (true, false, false, false));
    assert_eq!(on(|m| m.alt = true), (false, true, false, false));
    assert_eq!(on(|m| m.platform = true), (false, false, false, true));
    // Shift alone is text, so it only shows next to a special key.
    let mut keys = Keys::default();
    let shift = gpui::Modifiers {
        shift: true,
        ..Default::default()
    };
    let e = key(keys.down(&down("tab", shift, false, false)));
    assert_eq!(e.code, Code::BackTab);
    assert!(
        e.modifiers.shift && !e.modifiers.control && !e.modifiers.alt && !e.modifiers.super_key
    );
}
#[test]
fn ctrl_space_is_a_space_altgr_composes_and_unknown_names_make_no_chord() {
    let ctrl = gpui::Modifiers {
        control: true,
        ..Default::default()
    };
    let mut keys = Keys::default();
    assert_eq!(
        key(keys.down(&down("space", ctrl, false, false))).code,
        Code::Char(' ')
    );
    // AltGr arrives as control+alt and prefers the character it composes: the
    // commit supplies the scalar.
    let altgr = gpui::Modifiers {
        control: true,
        alt: true,
        ..Default::default()
    };
    assert_eq!(keys.down(&down("q", altgr, true, false)), None);
    assert_eq!(
        keys.commit("@"),
        Some(Input::Key(KeyEvent {
            code: Code::Char('@'),
            kind: KeyKind::Press,
            modifiers: Default::default(),
            state: Default::default(),
        }))
    );
    // A key name that is neither special nor one scalar makes no chord.
    assert_eq!(keys.down(&down("nonsense", ctrl, false, false)), None);
    assert_eq!(keys.down(&down("f25", ctrl, false, false)), None);
    assert_eq!(keys.down(&down("f0", ctrl, false, false)), None);
}
#[test]
fn a_non_printing_key_cancels_a_dead_key_but_not_the_characters_owed_before_it() {
    let mut keys = Keys::default();
    let a = down("a", Default::default(), false, false);
    let dead = down("^", Default::default(), true, false);
    let left = down("left", Default::default(), false, false);
    assert_eq!(keys.down(&a), None);
    assert_eq!(keys.down(&dead), None);
    assert!(keys.down(&left).is_some());
    assert!(is(key(keys.commit("a")), KeyKind::Press, 'a'));
    // No composition is left to come: the next commit is just text.
    assert_eq!(keys.commit("x"), Some(Input::Text("x".into())));
}
#[test]
fn space_is_a_printable_key_whose_commit_is_its_character() {
    let mut keys = Keys::default();
    let space = down("space", Default::default(), false, false);
    assert_eq!(keys.down(&space), None);
    assert!(is(key(keys.commit(" ")), KeyKind::Press, ' '));
    assert!(is(key(keys.up(&space.keystroke)), KeyKind::Release, ' '));
}
#[test]
fn only_a_bare_character_key_that_prefers_text_is_a_dead_key() {
    let mods = |control, alt, platform| gpui::Modifiers {
        control,
        alt,
        platform,
        ..Default::default()
    };
    for m in [
        mods(true, false, false),
        mods(false, true, false),
        mods(false, false, true),
    ] {
        let mut keys = Keys::default();
        assert_eq!(keys.down(&down("q", m, true, false)), None);
        assert!(is(key(keys.commit("@")), KeyKind::Press, '@'));
    }
    let mut keys = Keys::default();
    assert_eq!(keys.down(&down("q", Default::default(), true, false)), None);
    assert_eq!(keys.commit("é"), Some(Input::Text("é".into())));
}
#[test]
fn a_key_up_before_its_character_drops_only_that_key_from_the_queue() {
    let mut keys = Keys::default();
    let a = down("a", Default::default(), false, false);
    let b = down("b", Default::default(), false, false);
    keys.down(&a);
    keys.down(&b);
    assert_eq!(keys.up(&a.keystroke), None);
    assert!(is(key(keys.commit("b")), KeyKind::Press, 'b'));
    assert!(is(key(keys.up(&b.keystroke)), KeyKind::Release, 'b'));
    assert_eq!(keys.up(&a.keystroke), None);
}
