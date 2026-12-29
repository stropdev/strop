use super::*;

fn decode(reads: &[&[u8]]) -> Vec<Decoded> {
    let mut decoder = Decoder::default();
    let mut out = Vec::new();
    for read in reads {
        decoder.feed(read, false, &mut out);
    }
    out
}

fn keys(reads: &[&[u8]]) -> Vec<(KeyCode, Modifiers)> {
    decode(reads)
        .into_iter()
        .map(|event| match event {
            Decoded::Key(key) => (key.code, key.modifiers),
            other => panic!("not a key: {other:?}"),
        })
        .collect()
}

#[test]
fn kitty_matches_the_shared_key_table() {
    let table: Vec<serde_json::Value> = serde_json::from_str(include_str!("keys.json")).unwrap();
    for entry in table {
        let seq = entry["kitty"].as_str().unwrap();
        let decoded = decode(&[seq.as_bytes()]);
        let [Decoded::Key(event)] = decoded.as_slice() else {
            panic!("not one key: {seq:?}")
        };
        assert_eq!(
            serde_json::to_value(event).unwrap(),
            entry["event"],
            "{seq:?}"
        );
    }
}

const NONE: Modifiers = Modifiers {
    shift: false,
    control: false,
    alt: false,
    super_key: false,
    hyper: false,
    meta: false,
};
const ALT: Modifiers = Modifiers { alt: true, ..NONE };
const CTRL: Modifiers = Modifiers {
    control: true,
    ..NONE
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};

#[test]
fn two_escapes_in_one_read_are_two_escape_keys() {
    // B4: crossterm reported one Esc for `\x1b\x1b`.
    assert_eq!(
        keys(&[b"\x1b\x1b"]),
        [(KeyCode::Escape, NONE), (KeyCode::Escape, NONE)]
    );
    assert_eq!(
        keys(&[b"\x1b\x1b\x1b"]),
        [(KeyCode::Escape, NONE); 3],
        "every Escape counts"
    );
}

#[test]
fn escape_then_a_key_is_alt_and_a_lone_escape_is_escape() {
    assert_eq!(keys(&[b"\x1bx"]), [(KeyCode::Char('x'), ALT)]);
    assert_eq!(
        keys(&[b"\x1bX"]),
        [(
            KeyCode::Char('X'),
            Modifiers {
                alt: true,
                shift: true,
                ..NONE
            }
        )]
    );
    assert_eq!(keys(&[b"\x1b\r"]), [(KeyCode::Enter, ALT)]);
    assert_eq!(keys(&[b"\x1b"]), [(KeyCode::Escape, NONE)]);
    // Esc, then Alt-x: the second ESC starts the alt chord.
    assert_eq!(
        keys(&[b"\x1b\x1bx"]),
        [(KeyCode::Escape, NONE), (KeyCode::Char('x'), ALT)]
    );
}

#[test]
fn alt_consumes_exactly_one_utf8_character_even_across_reads() {
    assert_eq!(
        keys(&[b"\x1b\xf0\x9f", b"\x8e\x89x"]),
        [(KeyCode::Char('🎉'), ALT), (KeyCode::Char('x'), NONE)]
    );
    // A broken sequence drops the Alt prefix, not the next valid key.
    assert_eq!(keys(&[b"\x1b\xe7", b"x"]), [(KeyCode::Char('x'), NONE)]);
}

#[test]
fn a_full_read_waits_for_the_rest_of_a_sequence() {
    let mut decoder = Decoder::default();
    let mut out = Vec::new();
    decoder.feed(b"a\x1b", true, &mut out);
    assert_eq!(out.len(), 1, "the trailing ESC may begin a sequence");
    decoder.feed(b"[A", false, &mut out);
    assert_eq!(out[1], plain(KeyCode::Up));
    // CSI and UTF-8 split across reads always wait.
    assert_eq!(keys(&[b"\x1b[1;5", b"C"]), [(KeyCode::Right, CTRL)]);
    assert_eq!(keys(&[b"\xe7\x95", b"\x8c"]), [(KeyCode::Char('界'), NONE)]);
}

#[test]
fn control_bytes_and_text() {
    assert_eq!(
        keys(&[b"\x01\r\t\x7f\x00\x1e"]),
        [
            (KeyCode::Char('a'), CTRL),
            (KeyCode::Enter, NONE),
            (KeyCode::Tab, NONE),
            (KeyCode::Backspace, NONE),
            (KeyCode::Char(' '), CTRL),
            (KeyCode::Char('6'), CTRL),
        ]
    );
    assert_eq!(
        keys(&["aé".as_bytes()]),
        [(KeyCode::Char('a'), NONE), (KeyCode::Char('é'), NONE)]
    );
}

#[test]
fn legacy_cursor_function_and_editing_keys() {
    assert_eq!(
        keys(&[b"\x1b[A\x1bOB\x1b[1;3D\x1b[3~\x1b[5;5~\x1b[15~\x1bOQ\x1b[Z\x1b[[A"]),
        [
            (KeyCode::Up, NONE),
            (KeyCode::Down, NONE),
            (KeyCode::Left, ALT),
            (KeyCode::Delete, NONE),
            (KeyCode::PageUp, CTRL),
            (KeyCode::Function(5), NONE),
            (KeyCode::Function(2), NONE),
            (KeyCode::BackTab, SHIFT),
            (KeyCode::Function(1), NONE),
        ]
    );
}

#[test]
fn ss3_and_csi_agree_on_cursor_and_function_keys() {
    for (last, code) in [
        ('A', KeyCode::Up),
        ('B', KeyCode::Down),
        ('C', KeyCode::Right),
        ('D', KeyCode::Left),
        ('H', KeyCode::Home),
        ('F', KeyCode::End),
        ('P', KeyCode::Function(1)),
        ('Q', KeyCode::Function(2)),
        ('S', KeyCode::Function(4)),
    ] {
        for (prefix, modifiers) in [("\x1bO", NONE), ("\x1b[", NONE), ("\x1b[1;5", CTRL)] {
            let seq = format!("{prefix}{last}");
            assert_eq!(keys(&[seq.as_bytes()]), [(code, modifiers)], "{seq:?}");
        }
    }
    // SS3 R is F3, but CSI R is reserved for cursor reports.
    assert_eq!(
        keys(&[b"\x1bOR\x1b[R\x1b[1;5R"]),
        [(KeyCode::Function(3), NONE)]
    );
}

#[test]
fn tilde_keys_accept_both_home_and_end_codes_and_extended_functions() {
    for (number, code) in [
        (1, KeyCode::Home),
        (7, KeyCode::Home),
        (4, KeyCode::End),
        (8, KeyCode::End),
        // Crossterm's legacy tilde ranges overlap at F14.
        (28, KeyCode::Function(13)),
        (29, KeyCode::Function(14)),
        (31, KeyCode::Function(14)),
        (34, KeyCode::Function(17)),
    ] {
        let seq = format!("\x1b[{number};2~");
        assert_eq!(keys(&[seq.as_bytes()]), [(code, SHIFT)], "{seq:?}");
    }
}

#[test]
fn kitty_keypad_codes_keep_the_keypad_flag_and_repeat_kind() {
    let codes = "0123456789./*-+".chars().map(KeyCode::Char).chain([
        KeyCode::Enter,
        KeyCode::Char('='),
        KeyCode::Char(','),
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Home,
        KeyCode::End,
        KeyCode::Insert,
        KeyCode::Delete,
        KeyCode::KeypadBegin,
    ]);
    for (number, code) in (57399..).zip(codes) {
        let seq = format!("\x1b[{number};5:2u");
        let mut expected = KeyEvent::press(code);
        expected.modifiers = CTRL;
        expected.kind = KeyKind::Repeat;
        expected.state.keypad = true;
        assert_eq!(
            decode(&[seq.as_bytes()]),
            [Decoded::Key(expected)],
            "{seq:?}"
        );
    }
}

#[test]
fn kitty_system_keys_are_not_private_use_text_and_pause_is_not_media_pause() {
    for (number, code) in [
        (57358, KeyCode::CapsLock),
        (57359, KeyCode::ScrollLock),
        (57360, KeyCode::NumLock),
        (57361, KeyCode::PrintScreen),
        (57362, KeyCode::Pause),
        (57363, KeyCode::Menu),
        (57429, KeyCode::Media(MediaKey::Pause)),
    ] {
        let digits = number.to_string();
        assert_eq!(
            decode(&[b"\x1b[", digits.as_bytes(), b"u"]),
            [Decoded::Key(KeyEvent::press(code))],
            "CSI {number} u"
        );
    }
}

#[test]
fn kitty_extended_function_keys_are_not_keypad_keys() {
    for (number, function) in (57376..=57398).zip(13..=35) {
        let seq = format!("\x1b[{number}u");
        let expected = KeyEvent::press(KeyCode::Function(function));
        assert_eq!(
            decode(&[seq.as_bytes()]),
            [Decoded::Key(expected)],
            "{seq:?}"
        );
    }
}

#[test]
fn kitty_keys_keep_kind_alternates_and_keypad() {
    // `:` reported as Shift+semicolon with the shifted alternate.
    assert_eq!(keys(&[b"\x1b[59:58;2u"]), [(KeyCode::Char(':'), NONE)]);
    assert_eq!(keys(&[b"\x1b[27u"]), [(KeyCode::Escape, NONE)]);
    assert_eq!(keys(&[b"\x1b[27u\x1b[27u"]), [(KeyCode::Escape, NONE); 2]);
    let [Decoded::Key(release)] = &decode(&[b"\x1b[97;5:3u"])[..] else {
        panic!("one key")
    };
    assert_eq!(
        (release.code, release.modifiers, release.kind),
        (KeyCode::Char('a'), CTRL, KeyKind::Release)
    );
    let [Decoded::Key(keypad)] = &decode(&[b"\x1b[57414u"])[..] else {
        panic!("one key")
    };
    assert_eq!((keypad.code, keypad.state.keypad), (KeyCode::Enter, true));
    assert_eq!(
        keys(&[b"\x1b[57441;2u"]),
        [(KeyCode::Modifier(ModifierKey::LeftShift), SHIFT)]
    );
    assert_eq!(keys(&[b"\x1b[9;2u"]), [(KeyCode::BackTab, SHIFT)]);
}

#[test]
fn paste_focus_and_reports() {
    assert_eq!(
        decode(&[b"\x1b[200~one\x1b\ntwo", b"\x1b[201~x"]),
        [
            Decoded::Paste("one\x1b\ntwo".into()),
            plain(KeyCode::Char('x'))
        ]
    );
    assert_eq!(
        decode(&[b"\x1b[I\x1b[O"]),
        [Decoded::Focus(true), Decoded::Focus(false)]
    );
    // Terminal reports carry no input and never leak as keys.
    assert_eq!(keys(&[b"\x1b[?15u\x1b[12;40R\x1b[?64;1c"]), []);
}

#[test]
fn an_x10_mouse_report_is_swallowed_whole() {
    // #355: `ESC [ M` and three payload bytes were typed as keys
    assert_eq!(keys(&[b"\x1b[M #!x"]), [(KeyCode::Char('x'), NONE)]);
    // split across reads, it waits for its payload
    assert_eq!(
        keys(&[b"\x1b[M ", b"#!", b"y"]),
        [(KeyCode::Char('y'), NONE)]
    );
    // A report ending exactly at the read boundary is complete. It must
    // not stay buffered waiting for a seventh byte.
    let mut decoder = Decoder::default();
    let mut out = Vec::new();
    decoder.feed(b"\x1b[M #", false, &mut out);
    decoder.feed(b"!", false, &mut out);
    assert!(out.is_empty());
    assert!(decoder.pending.is_empty());
}

#[test]
fn sgr_mouse_reports_decode_to_events_between_keys() {
    use strop_server::input::{MouseButton, MouseKind};
    let events = decode(&[b"a\x1b[<0;3;2M\x1b[<0;3;2mb"]);
    assert_eq!(events.len(), 4);
    assert_eq!(events[0], plain(KeyCode::Char('a')));
    let Decoded::Mouse(press) = events[1] else {
        panic!("not a mouse report: {:?}", events[1]);
    };
    assert_eq!(press.kind, MouseKind::Press(MouseButton::Left));
    assert_eq!((press.column, press.row), (2, 1));
    let Decoded::Mouse(release) = events[2] else {
        panic!("not a mouse report: {:?}", events[2]);
    };
    assert_eq!(release.kind, MouseKind::Release(MouseButton::Left));
    assert_eq!(events[3], plain(KeyCode::Char('b')));
}

fn check_split_equivalence(
    bytes: &[u8],
    feed_split: impl Fn(&[u8], usize) -> (Vec<Decoded>, Vec<u8>),
) -> Result<(), String> {
    let mut whole = Decoder::default();
    let mut expected = Vec::new();
    whole.feed(bytes, false, &mut expected);
    for split in 1..bytes.len() {
        let (got, pending) = feed_split(bytes, split);
        if got != expected || pending != whole.pending {
            return Err(format!(
                "split at {split} of {bytes:?} diverged: got {got:?} (pending {pending:?}), expected {expected:?} (pending {:?})",
                whole.pending
            ));
        }
    }
    Ok(())
}

/// Bounded check (#1029 — bounded, not proved): exhaustive over every 1-byte
/// (256) and 2-byte (65,536) sequence for both `more = false` and `more = true`
/// (131,584 inputs). Asserts no panic, strict progress (`1 <= used <= len`) on
/// every complete step, and bounded residual pending bytes.
#[test]
fn bounded_decoder_exhaustive_1_and_2_byte_progress_and_totality() {
    for more in [false, true] {
        for b0 in 0u8..=255 {
            let buf = [b0];
            match step(&buf, more) {
                Step::Event(used, _) | Step::Skip(used) => {
                    assert!(
                        (1..=buf.len()).contains(&used),
                        "invalid step width {used} for {buf:?}"
                    );
                }
                Step::Incomplete => {}
            }
            let mut dec = Decoder::default();
            let mut out = Vec::new();
            dec.feed(&buf, more, &mut out);
            assert!(dec.pending.len() <= buf.len());
        }
        for b0 in 0u8..=255 {
            for b1 in 0u8..=255 {
                let buf = [b0, b1];
                match step(&buf, more) {
                    Step::Event(used, _) | Step::Skip(used) => {
                        assert!(
                            (1..=buf.len()).contains(&used),
                            "invalid step width {used} for {buf:?}"
                        );
                    }
                    Step::Incomplete => {}
                }
                let mut dec = Decoder::default();
                let mut out = Vec::new();
                dec.feed(&buf, more, &mut out);
                assert!(dec.pending.len() <= buf.len());
            }
        }
    }
}

/// Bounded check (#1029 — bounded, not proved): split-read equivalence across
/// a structured corpus up to 32 bytes (UTF-8, ESC ESC, Alt chords, SS3, Linux
/// F1-F5, X10/SGR mouse, xterm/special/kitty CSI, bracketed paste, reports,
/// malformed bytes), plus the single documented lone-ESC (`more = false`) rule.
#[test]
fn bounded_decoder_split_read_equivalence_and_lone_esc_exception() {
    let corpus: &[&[u8]] = &[
        b"a",
        b"ab\r\t\x7f\x00\x01\x1a\x1c\x1f",
        "é中🦀".as_bytes(),
        b"\xc3\x28\xe2\x28\xa1\xf0\x28\x8c\x28\x80\xff",
        b"\x1b\x1b",
        b"\x1b\x1b\x1b",
        b"\x1bx\x1bX",
        "\x1bé".as_bytes(),
        b"\x1bOA\x1bOP\x1bOZ",
        b"\x1b[[A\x1b[[E\x1b[[Z",
        b"\x1b[A\x1b[1;5A\x1b[5A\x1b[15;2~",
        b"\x1b[97;5u\x1b[59:58;2u",
        b"\x1b[97;65u\x1b[57399;129u",
        b"\x1b[M #!x",
        b"\x1b[<0;3;2M\x1b[<0;3;2mb",
        b"\x1b[I\x1b[O\x1b[?15u\x1b[12;40R",
        b"\x1b[200~hello\nworld\x1b[201~",
        b"\x1b[200~partial",
        b"x\x1b[1;2",
    ];
    let honest_split = |bytes: &[u8], split: usize| {
        let mut dec = Decoder::default();
        let mut out = Vec::new();
        dec.feed(&bytes[..split], true, &mut out);
        dec.feed(&bytes[split..], false, &mut out);
        (out, dec.pending)
    };
    for &seq in corpus {
        assert!(seq.len() <= 32, "corpus entry exceeds 32-byte bound");
        check_split_equivalence(seq, honest_split).expect("honest split must match whole read");
        // Byte-by-byte streaming (`more = true` until final byte) must also match.
        let mut whole = Decoder::default();
        let mut expected = Vec::new();
        whole.feed(seq, false, &mut expected);
        let mut streamed = Decoder::default();
        let mut got = Vec::new();
        for (idx, byte) in seq.iter().enumerate() {
            streamed.feed(&[*byte], idx + 1 < seq.len(), &mut got);
        }
        assert_eq!(got, expected, "byte-by-byte diverged for {seq:?}");
        assert_eq!(
            streamed.pending, whole.pending,
            "pending diverged for {seq:?}"
        );
    }
    // Documented exception: a trailing lone ESC with `more = false` commits as
    // Escape immediately rather than waiting for a following byte.
    let mut dec = Decoder::default();
    let mut out = Vec::new();
    dec.feed(b"\x1b", false, &mut out);
    dec.feed(b"a", false, &mut out);
    assert_eq!(out, [plain(KeyCode::Escape), plain(KeyCode::Char('a'))]);
}

/// Planted-fault negative (#1029): committing a split prefix with `more = false`
/// breaks split-read equivalence on `\x1b[A` and must be caught by the oracle.
#[test]
fn bounded_decoder_planted_fault_is_caught() {
    let buggy_split = |bytes: &[u8], split: usize| {
        let mut dec = Decoder::default();
        let mut out = Vec::new();
        dec.feed(&bytes[..split], false, &mut out);
        dec.feed(&bytes[split..], false, &mut out);
        (out, dec.pending)
    };
    let err = check_split_equivalence(b"\x1b[A", buggy_split)
        .expect_err("planted split-read bug must be caught");
    assert!(err.contains("diverged"), "unexpected failure: {err}");
}
