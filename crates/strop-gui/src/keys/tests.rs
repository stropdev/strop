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
    let rows: Vec<Entry> =
        serde_json::from_str(include_str!("../../../strop-bridge/tests/keys.json")).unwrap();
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
