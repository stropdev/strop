use super::*;
use strop_core::frontend_input::{
    Input, KeyCode, KeyEvent, KeyKind, MediaKey, ModifierKey, Modifiers,
};

fn terminal() -> Vt {
    Vt::new(
        SessionId::new(1),
        Geometry {
            columns: 20,
            rows: 4,
            revision: 1,
        },
        None,
    )
    .unwrap()
}

fn send(event: KeyEvent) -> Result<Vec<u8>, String> {
    terminal()
        .input(&Input::Key(event))
        .map(|emission| emission.reply)
        .map_err(|error| error.to_string())
}

fn with(code: KeyCode, modifiers: Modifiers) -> KeyEvent {
    KeyEvent {
        modifiers,
        ..KeyEvent::press(code)
    }
}

fn ok(event: KeyEvent) -> Vec<u8> {
    send(event).unwrap()
}

#[test]
fn plain_keys_encode_as_a_terminal_expects() {
    for (code, bytes) in [
        (KeyCode::Char('a'), &b"a"[..]),
        (KeyCode::Enter, b"\r"),
        (KeyCode::Tab, b"\t"),
        (KeyCode::Escape, b"\x1b"),
        (KeyCode::Backspace, b"\x7f"),
        (KeyCode::Up, b"\x1b[A"),
        (KeyCode::Home, b"\x1b[H"),
        (KeyCode::PageUp, b"\x1b[5~"),
        (KeyCode::Delete, b"\x1b[3~"),
        (KeyCode::BackTab, b"\x1b[Z"),
        (KeyCode::Function(1), b"\x1bOP"),
        (KeyCode::Function(12), b"\x1b[24~"),
        (KeyCode::Function(25), b"\x1b[46~"),
    ] {
        assert_eq!(ok(KeyEvent::press(code)), bytes, "{code:?}");
    }
}

#[test]
fn modifiers_change_the_encoding() {
    let none = Modifiers::default();
    let ctrl = Modifiers {
        control: true,
        ..none
    };
    let alt = Modifiers { alt: true, ..none };
    assert_eq!(ok(with(KeyCode::Char('c'), ctrl)), b"\x03");
    assert_eq!(ok(with(KeyCode::Char('x'), alt)), b"\x1bx");
}

/// A shell without the kitty protocol sees only text, so Caps Lock must be in it (#433).
#[test]
fn caps_lock_reaches_a_legacy_program_as_the_character_it_types() {
    let locked = |code, modifiers| {
        let mut event = with(code, modifiers);
        event.state.caps_lock = true;
        event
    };
    let none = Modifiers::default();
    let shift = Modifiers {
        shift: true,
        ..none
    };
    let ctrl = Modifiers {
        control: true,
        ..none
    };
    assert_eq!(ok(locked(KeyCode::Char('a'), none)), b"A");
    assert_eq!(ok(locked(KeyCode::Char('A'), none)), b"a");
    assert_eq!(ok(locked(KeyCode::Char('a'), shift)), b"a");
    assert_eq!(ok(locked(KeyCode::Char('1'), none)), b"1");
    assert_eq!(ok(locked(KeyCode::Char('c'), ctrl)), b"\x03");
}

/// A program that negotiated the protocol still gets the key and the lock bit.
#[test]
fn caps_lock_reaches_a_kitty_program_as_the_unshifted_key_and_its_state() {
    let mut vt = terminal();
    vt.keyboard_capabilities(strop_terminal::model::SUPPORTED_KEYBOARD_FLAGS)
        .unwrap();
    vt.feed(b"\x1b[>8u").unwrap();
    let mut event = KeyEvent::press(KeyCode::Char('a'));
    event.state.caps_lock = true;
    let reply = vt.input(&Input::Key(event)).unwrap().reply;
    assert_eq!(String::from_utf8_lossy(&reply), "\x1b[97;65u");
}

#[test]
fn nul_is_control_space() {
    assert_eq!(ok(KeyEvent::press(KeyCode::Null)), b"\0");
    assert_eq!(ok(KeyEvent::press(KeyCode::Char('\0'))), b"\0");
}

#[test]
fn unrepresentable_keys_are_unavailable_not_silent() {
    for event in [
        KeyEvent::press(KeyCode::Function(0)),
        KeyEvent::press(KeyCode::Function(26)),
        with(
            KeyCode::Char('a'),
            Modifiers {
                hyper: true,
                ..Modifiers::default()
            },
        ),
        with(
            KeyCode::Char('a'),
            Modifiers {
                meta: true,
                ..Modifiers::default()
            },
        ),
        KeyEvent::press(KeyCode::Media(MediaKey::Play)),
        KeyEvent::press(KeyCode::Modifier(ModifierKey::LeftHyper)),
    ] {
        let error = send(event).unwrap_err();
        assert!(error.contains("unavailable"), "{event:?}: {error}");
    }
}

#[test]
fn releases_and_bare_modifiers_send_nothing_in_legacy_mode() {
    assert_eq!(
        ok(KeyEvent {
            kind: KeyKind::Release,
            ..KeyEvent::press(KeyCode::Char('a'))
        }),
        b""
    );
    assert_eq!(
        ok(KeyEvent::press(KeyCode::Modifier(ModifierKey::LeftShift))),
        b""
    );
}

#[test]
fn every_named_media_and_modifier_key_has_a_native_name() {
    use super::input::{media_name, modifier_name};
    for (key, name) in [
        (MediaKey::PlayPause, "MediaPlayPause"),
        (MediaKey::Stop, "MediaStop"),
        (MediaKey::TrackNext, "MediaTrackNext"),
        (MediaKey::TrackPrevious, "MediaTrackPrevious"),
        (MediaKey::LowerVolume, "LowerVolume"),
        (MediaKey::RaiseVolume, "RaiseVolume"),
        (MediaKey::MuteVolume, "MuteVolume"),
    ] {
        assert_eq!(media_name(key).unwrap().to_str().unwrap(), name);
    }
    for key in [
        MediaKey::Play,
        MediaKey::Pause,
        MediaKey::Reverse,
        MediaKey::FastForward,
        MediaKey::Rewind,
        MediaKey::Record,
    ] {
        assert!(media_name(key).is_err(), "{key:?}");
    }
    for (key, name) in [
        (ModifierKey::LeftShift, "LeftShift"),
        (ModifierKey::RightShift, "RightShift"),
        (ModifierKey::LeftControl, "LeftControl"),
        (ModifierKey::RightControl, "RightControl"),
        (ModifierKey::LeftAlt, "LeftAlt"),
        (ModifierKey::RightAlt, "RightAlt"),
        (ModifierKey::LeftSuper, "LeftSuper"),
        (ModifierKey::RightSuper, "RightSuper"),
    ] {
        assert_eq!(modifier_name(key).unwrap().to_str().unwrap(), name);
    }
    for key in [
        ModifierKey::LeftHyper,
        ModifierKey::LeftMeta,
        ModifierKey::RightHyper,
        ModifierKey::RightMeta,
        ModifierKey::IsoLevel3Shift,
        ModifierKey::IsoLevel5Shift,
    ] {
        assert!(modifier_name(key).is_err(), "{key:?}");
    }
}
