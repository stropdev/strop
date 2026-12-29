//! Binary encoding and decoding of Protocol 3 `Client::Input` (`0x10`).
use super::{invalid, WireReader, WireWriter};
use crate::input::{
    Input, KeyCode, KeyEvent, KeyKind, KeyState, MediaKey, ModifierKey, Modifiers, MouseButton,
    MouseEvent, MouseKind, Wheel,
};
use std::io;

fn encode_modifiers(m: Modifiers) -> u8 {
    u8::from(m.shift)
        | (u8::from(m.control) << 1)
        | (u8::from(m.alt) << 2)
        | (u8::from(m.super_key) << 3)
        | (u8::from(m.hyper) << 4)
        | (u8::from(m.meta) << 5)
}

fn decode_modifiers(bits: u8) -> io::Result<Modifiers> {
    if bits & !0x3f != 0 {
        return Err(invalid("unknown bridge modifier bits"));
    }
    Ok(Modifiers {
        shift: bits & (1 << 0) != 0,
        control: bits & (1 << 1) != 0,
        alt: bits & (1 << 2) != 0,
        super_key: bits & (1 << 3) != 0,
        hyper: bits & (1 << 4) != 0,
        meta: bits & (1 << 5) != 0,
    })
}

fn encode_key_state(s: KeyState) -> u8 {
    u8::from(s.keypad) | (u8::from(s.caps_lock) << 1) | (u8::from(s.num_lock) << 2)
}

fn decode_key_state(bits: u8) -> io::Result<KeyState> {
    if bits & !0x07 != 0 {
        return Err(invalid("unknown bridge KeyState bits"));
    }
    Ok(KeyState {
        keypad: bits & (1 << 0) != 0,
        caps_lock: bits & (1 << 1) != 0,
        num_lock: bits & (1 << 2) != 0,
    })
}

pub(super) fn write_input(out: &mut WireWriter, input: &Input) -> io::Result<()> {
    match input {
        Input::Key(key) => {
            out.write_u8(0)?;
            write_key_code(out, key.code)?;
            out.write_u8(encode_modifiers(key.modifiers))?;
            let kind = match key.kind {
                KeyKind::Press => 0,
                KeyKind::Repeat => 1,
                KeyKind::Release => 2,
            };
            out.write_u8(kind)?;
            out.write_u8(encode_key_state(key.state))
        }
        Input::Text(text) => {
            out.write_u8(1)?;
            out.write_str32(text)
        }
        Input::Paste(text) => {
            out.write_u8(2)?;
            out.write_str32(text)
        }
        Input::Mouse(mouse) => {
            out.write_u8(3)?;
            let (kind_tag, sub_tag) = match mouse.kind {
                MouseKind::Press(b) => (0, encode_mouse_button(b)),
                MouseKind::Drag(b) => (1, encode_mouse_button(b)),
                MouseKind::Release(b) => (2, encode_mouse_button(b)),
                MouseKind::Wheel(w) => (
                    3,
                    match w {
                        Wheel::Up => 0,
                        Wheel::Down => 1,
                        Wheel::Left => 2,
                        Wheel::Right => 3,
                    },
                ),
            };
            out.write_u8(kind_tag)?;
            out.write_u8(sub_tag)?;
            out.write_u16(mouse.column)?;
            out.write_u16(mouse.row)?;
            out.write_u8(encode_modifiers(mouse.modifiers))?;
            out.write_u8(mouse.clicks)
        }
    }
}

pub(super) fn read_input(input: &mut WireReader<'_>) -> io::Result<Input> {
    match input.read_u8()? {
        0 => {
            let code = read_key_code(input)?;
            let modifiers = decode_modifiers(input.read_u8()?)?;
            let kind = match input.read_u8()? {
                0 => KeyKind::Press,
                1 => KeyKind::Repeat,
                2 => KeyKind::Release,
                _ => return Err(invalid("invalid bridge KeyKind")),
            };
            let state = decode_key_state(input.read_u8()?)?;
            Ok(Input::Key(KeyEvent {
                code,
                modifiers,
                kind,
                state,
            }))
        }
        1 => Ok(Input::Text(input.read_str32()?)),
        2 => Ok(Input::Paste(input.read_str32()?)),
        3 => {
            let kind_tag = input.read_u8()?;
            let sub_tag = input.read_u8()?;
            let kind = match kind_tag {
                0 => MouseKind::Press(decode_mouse_button(sub_tag)?),
                1 => MouseKind::Drag(decode_mouse_button(sub_tag)?),
                2 => MouseKind::Release(decode_mouse_button(sub_tag)?),
                3 => MouseKind::Wheel(match sub_tag {
                    0 => Wheel::Up,
                    1 => Wheel::Down,
                    2 => Wheel::Left,
                    3 => Wheel::Right,
                    _ => return Err(invalid("invalid bridge Wheel direction")),
                }),
                _ => return Err(invalid("invalid bridge MouseKind")),
            };
            let column = input.read_u16()?;
            let row = input.read_u16()?;
            let modifiers = decode_modifiers(input.read_u8()?)?;
            let clicks = input.read_u8()?;
            Ok(Input::Mouse(MouseEvent {
                kind,
                column,
                row,
                modifiers,
                clicks,
            }))
        }
        _ => Err(invalid("invalid bridge Input variant")),
    }
}

fn encode_mouse_button(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    }
}

fn decode_mouse_button(tag: u8) -> io::Result<MouseButton> {
    match tag {
        0 => Ok(MouseButton::Left),
        1 => Ok(MouseButton::Middle),
        2 => Ok(MouseButton::Right),
        _ => Err(invalid("invalid bridge MouseButton")),
    }
}

fn write_key_code(out: &mut WireWriter, code: KeyCode) -> io::Result<()> {
    match code {
        KeyCode::Char(c) => {
            out.write_u8(0)?;
            out.write_u32(u32::from(c))
        }
        KeyCode::Function(n) => {
            out.write_u8(1)?;
            out.write_u8(n)
        }
        KeyCode::Escape => out.write_u8(2),
        KeyCode::Enter => out.write_u8(3),
        KeyCode::Backspace => out.write_u8(4),
        KeyCode::Up => out.write_u8(5),
        KeyCode::Down => out.write_u8(6),
        KeyCode::Left => out.write_u8(7),
        KeyCode::Right => out.write_u8(8),
        KeyCode::Home => out.write_u8(9),
        KeyCode::End => out.write_u8(10),
        KeyCode::PageUp => out.write_u8(11),
        KeyCode::PageDown => out.write_u8(12),
        KeyCode::Tab => out.write_u8(13),
        KeyCode::BackTab => out.write_u8(14),
        KeyCode::Delete => out.write_u8(15),
        KeyCode::Insert => out.write_u8(16),
        KeyCode::Null => out.write_u8(17),
        KeyCode::CapsLock => out.write_u8(18),
        KeyCode::ScrollLock => out.write_u8(19),
        KeyCode::NumLock => out.write_u8(20),
        KeyCode::PrintScreen => out.write_u8(21),
        KeyCode::Pause => out.write_u8(22),
        KeyCode::Menu => out.write_u8(23),
        KeyCode::KeypadBegin => out.write_u8(24),
        KeyCode::Media(media) => {
            out.write_u8(25)?;
            let tag = match media {
                MediaKey::Play => 0,
                MediaKey::Pause => 1,
                MediaKey::PlayPause => 2,
                MediaKey::Reverse => 3,
                MediaKey::Stop => 4,
                MediaKey::FastForward => 5,
                MediaKey::Rewind => 6,
                MediaKey::TrackNext => 7,
                MediaKey::TrackPrevious => 8,
                MediaKey::Record => 9,
                MediaKey::LowerVolume => 10,
                MediaKey::RaiseVolume => 11,
                MediaKey::MuteVolume => 12,
            };
            out.write_u8(tag)
        }
        KeyCode::Modifier(modifier) => {
            out.write_u8(26)?;
            let tag = match modifier {
                ModifierKey::LeftShift => 0,
                ModifierKey::LeftControl => 1,
                ModifierKey::LeftAlt => 2,
                ModifierKey::LeftSuper => 3,
                ModifierKey::LeftHyper => 4,
                ModifierKey::LeftMeta => 5,
                ModifierKey::RightShift => 6,
                ModifierKey::RightControl => 7,
                ModifierKey::RightAlt => 8,
                ModifierKey::RightSuper => 9,
                ModifierKey::RightHyper => 10,
                ModifierKey::RightMeta => 11,
                ModifierKey::IsoLevel3Shift => 12,
                ModifierKey::IsoLevel5Shift => 13,
            };
            out.write_u8(tag)
        }
    }
}

fn read_key_code(input: &mut WireReader<'_>) -> io::Result<KeyCode> {
    Ok(match input.read_u8()? {
        0 => {
            let scalar = input.read_u32()?;
            let ch = char::from_u32(scalar)
                .ok_or_else(|| invalid("invalid Unicode scalar in KeyCode::Char"))?;
            KeyCode::Char(ch)
        }
        1 => KeyCode::Function(input.read_u8()?),
        2 => KeyCode::Escape,
        3 => KeyCode::Enter,
        4 => KeyCode::Backspace,
        5 => KeyCode::Up,
        6 => KeyCode::Down,
        7 => KeyCode::Left,
        8 => KeyCode::Right,
        9 => KeyCode::Home,
        10 => KeyCode::End,
        11 => KeyCode::PageUp,
        12 => KeyCode::PageDown,
        13 => KeyCode::Tab,
        14 => KeyCode::BackTab,
        15 => KeyCode::Delete,
        16 => KeyCode::Insert,
        17 => KeyCode::Null,
        18 => KeyCode::CapsLock,
        19 => KeyCode::ScrollLock,
        20 => KeyCode::NumLock,
        21 => KeyCode::PrintScreen,
        22 => KeyCode::Pause,
        23 => KeyCode::Menu,
        24 => KeyCode::KeypadBegin,
        25 => KeyCode::Media(match input.read_u8()? {
            0 => MediaKey::Play,
            1 => MediaKey::Pause,
            2 => MediaKey::PlayPause,
            3 => MediaKey::Reverse,
            4 => MediaKey::Stop,
            5 => MediaKey::FastForward,
            6 => MediaKey::Rewind,
            7 => MediaKey::TrackNext,
            8 => MediaKey::TrackPrevious,
            9 => MediaKey::Record,
            10 => MediaKey::LowerVolume,
            11 => MediaKey::RaiseVolume,
            12 => MediaKey::MuteVolume,
            _ => return Err(invalid("invalid bridge MediaKey")),
        }),
        26 => KeyCode::Modifier(match input.read_u8()? {
            0 => ModifierKey::LeftShift,
            1 => ModifierKey::LeftControl,
            2 => ModifierKey::LeftAlt,
            3 => ModifierKey::LeftSuper,
            4 => ModifierKey::LeftHyper,
            5 => ModifierKey::LeftMeta,
            6 => ModifierKey::RightShift,
            7 => ModifierKey::RightControl,
            8 => ModifierKey::RightAlt,
            9 => ModifierKey::RightSuper,
            10 => ModifierKey::RightHyper,
            11 => ModifierKey::RightMeta,
            12 => ModifierKey::IsoLevel3Shift,
            13 => ModifierKey::IsoLevel5Shift,
            _ => return Err(invalid("invalid bridge ModifierKey")),
        }),
        _ => return Err(invalid("invalid bridge KeyCode")),
    })
}
