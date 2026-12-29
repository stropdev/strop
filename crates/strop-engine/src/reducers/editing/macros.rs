//! Pure macro recording and register encoding helpers (`#501`, 0016 §macros).

use std::collections::HashMap;

use strop_core::frontend_input::Key;

use crate::world::registers::{Register, RegisterStore};
use crate::world::World;

/// A recording in progress: the keys typed since `q{register}`. They
/// become the register's macro at the closing `q`; until then `@{reg}`
/// replays what the register held before (Vim).
#[derive(Debug)]
pub(crate) struct Recording {
    pub(crate) register: char,
    pub(crate) keys: Vec<Key>,
}

/// `q{reg}`: start recording into `reg`.
pub(crate) fn start_recording(world: &mut World, recording: &mut Option<Recording>, reg: char) {
    if !(reg.is_ascii_alphanumeric() || reg == '"') {
        world.message = format!("q{reg}: not a register to record into");
        return;
    }
    *recording = Some(Recording {
        register: reg,
        keys: Vec::new(),
    });
    world.message = format!("recording @{reg}");
}

/// The closing `q`: persist typed keys into `macros` and `registers`.
pub(crate) fn stop_recording(
    world: &mut World,
    recording: &mut Option<Recording>,
    macros: &mut HashMap<char, Vec<Key>>,
    registers: &mut RegisterStore,
) {
    let Some(Recording { register, keys }) = recording.take() else {
        return;
    };
    macros.insert(register, keys);
    sync_register(macros, registers, register);
    world.message = format!("recorded @{register}");
}

/// A finished recording is register content (vim: `qa` fills `"a`).
pub(crate) fn sync_register(
    macros: &HashMap<char, Vec<Key>>,
    registers: &mut RegisterStore,
    reg: char,
) {
    let text: String = macros
        .get(&reg)
        .into_iter()
        .flatten()
        .filter_map(|key| key_char(*key))
        .collect();
    registers.set(reg, Register::characterwise(text));
}

/// Resolve the key stream to replay for `@{reg}` from `macros` or `register_text`.
pub(crate) fn resolve_keys(
    macros: &HashMap<char, Vec<Key>>,
    reg: char,
    fallback_text: impl FnOnce() -> String,
) -> Vec<Key> {
    match macros.get(&reg) {
        Some(keys) => keys.clone(),
        None => fallback_text().chars().map(char_key).collect(),
    }
}

/// Keys that are one character of register text, vim's encoding.
const CONTROL_KEYS: &[(Key, char)] = &[
    (Key::Esc, '\x1b'),
    (Key::Enter, '\r'),
    (Key::Tab, '\t'),
    (Key::CtrlSpace, '\0'),
    (Key::CtrlA, '\x01'),
    (Key::CtrlB, '\x02'),
    (Key::CtrlC, '\x03'),
    (Key::CtrlD, '\x04'),
    (Key::CtrlE, '\x05'),
    (Key::CtrlF, '\x06'),
    (Key::CtrlL, '\x0c'),
    (Key::CtrlN, '\x0e'),
    (Key::CtrlO, '\x0f'),
    (Key::CtrlP, '\x10'),
    (Key::CtrlQ, '\x11'),
    (Key::CtrlR, '\x12'),
    (Key::CtrlS, '\x13'),
    (Key::CtrlT, '\x14'),
    (Key::CtrlU, '\x15'),
    (Key::CtrlV, '\x16'),
    (Key::CtrlW, '\x17'),
    (Key::CtrlX, '\x18'),
    (Key::CtrlY, '\x19'),
    (Key::CtrlCaret, '\x1e'),
    (Key::Backspace, '\x7f'),
];

/// The register text of one recorded key; keys with no single-char
/// form (arrows, shift-tab) live only in the typed recording.
pub(crate) fn key_char(key: Key) -> Option<char> {
    match key {
        Key::Char(c) => Some(c),
        key => CONTROL_KEYS
            .iter()
            .find_map(|(control, c)| (*control == key).then_some(*c)),
    }
}

pub(crate) fn char_key(c: char) -> Key {
    CONTROL_KEYS
        .iter()
        .find_map(|(key, control)| (*control == c).then_some(*key))
        .unwrap_or(Key::Char(c))
}
