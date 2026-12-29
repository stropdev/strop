//! Physical/logical input facts before an editor or terminal chooses semantics.
//! No toolkit types, grammar normalization, native work or implicit key expansion.
use serde::{Deserialize, Serialize};

pub mod notation;

/// Normalized editor keys for admitted semantic input. Physical frontend input
/// retains its modifiers until the engine selects its owner.
#[tauten::persisted]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Key {
    Char(char),
    Esc,
    Enter,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    /// Vim's `<PageUp>` / `<PageDown>`: `Ctrl-B` / `Ctrl-F` in Normal.
    PageUp,
    PageDown,
    /// The forward-delete key.
    Delete,
    Tab,
    Backtab,
    /// Replace picker: exclude the row's whole file (vscode's toggle).
    /// Visual line-comment toggle; never an application quit command.
    CtrlC,
    CtrlD,
    CtrlR,
    /// vim's jump-back (ctrl-i forward is Tab in a terminal).
    CtrlO,
    /// ctrl-space: query suggestions in a query field (0051 R02).
    CtrlSpace,
    /// Insert completion selection/acceptance; fields retain their own keys.
    CtrlN,
    CtrlP,
    CtrlY,
    CtrlE,
    CtrlW,
    /// vim ctrl-a: add to the number at or after the cursor.
    CtrlA,
    /// Replace picker: exclude/include the selected match (0007 §2).
    CtrlX,
    /// vim ctrl-u/ctrl-f/ctrl-b: half/full page up.
    CtrlU,
    CtrlF,
    CtrlB,
    /// vim ctrl-^: alternate buffer.
    CtrlCaret,
    /// vim ctrl-v: visual block mode.
    CtrlV,
    /// vim ctrl-l: force a full terminal repaint (desync recovery).
    CtrlL,
    /// Search: toggle the With field (ctrl-r stays vim's register key).
    CtrlT,
    /// Unbound in Vim; idle Normal mode answers with a `:q` hint (#451).
    CtrlQ,
    /// Unbound in Vim; idle Normal mode answers with a `:w` hint (#451).
    CtrlS,
    /// Suspend the TUI process to the parent shell (`SIGTSTP` / `SIGCONT`, #1172).
    CtrlZ,
    /// Alt with a letter, where the focused surface binds that chord: a
    /// picker's search toggles (0093 §3.7). Everywhere else Alt keeps its
    /// terminal meaning — Escape, then the letter.
    Alt(char),
}

#[tauten::persisted]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyCode {
    Char(char),
    Function(u8),
    Escape,
    Enter,
    Backspace,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Tab,
    BackTab,
    Delete,
    Insert,
    Null,
    CapsLock,
    ScrollLock,
    NumLock,
    PrintScreen,
    Pause,
    Menu,
    KeypadBegin,
    Media(MediaKey),
    Modifier(ModifierKey),
}

#[tauten::persisted]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKey {
    Play,
    Pause,
    PlayPause,
    Reverse,
    Stop,
    FastForward,
    Rewind,
    TrackNext,
    TrackPrevious,
    Record,
    LowerVolume,
    RaiseVolume,
    MuteVolume,
}

#[tauten::persisted]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModifierKey {
    LeftShift,
    LeftControl,
    LeftAlt,
    LeftSuper,
    LeftHyper,
    LeftMeta,
    RightShift,
    RightControl,
    RightAlt,
    RightSuper,
    RightHyper,
    RightMeta,
    IsoLevel3Shift,
    IsoLevel5Shift,
}

#[tauten::persisted]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
    pub hyper: bool,
    pub meta: bool,
}

#[tauten::persisted]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyKind {
    #[default]
    Press,
    Repeat,
    Release,
}

#[tauten::persisted]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyState {
    pub keypad: bool,
    pub caps_lock: bool,
    pub num_lock: bool,
}

#[tauten::persisted]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyEvent {
    pub code: KeyCode,
    pub modifiers: Modifiers,
    pub kind: KeyKind,
    pub state: KeyState,
}

impl KeyEvent {
    pub const fn press(code: KeyCode) -> Self {
        Self {
            code,
            modifiers: Modifiers {
                shift: false,
                control: false,
                alt: false,
                super_key: false,
                hyper: false,
                meta: false,
            },
            kind: KeyKind::Press,
            state: KeyState {
                keypad: false,
                caps_lock: false,
                num_lock: false,
            },
        }
    }

    /// The character this key types, or `None` for a key that types none.
    ///
    /// The one rule for Shift and Caps Lock (#433). An enhanced keyboard
    /// reports `a` with Caps Lock as the unshifted `a` plus a state bit, and
    /// Shift either as a bit or as an already shifted scalar; a legacy
    /// terminal and the Windows window report the finished character with
    /// neither. Caps Lock flips the case Shift left, so both together type a
    /// lowercase letter. It leaves digits, punctuation, letters without a
    /// one-to-one case pair (`ß`), and every Ctrl, Alt or Super chord alone.
    pub fn typed(&self) -> Option<char> {
        let KeyCode::Char(ch) = self.code else {
            return None;
        };
        let held = self.modifiers;
        if held.control {
            return Some(ch);
        }
        let shifted = if held.shift { upper(ch) } else { ch };
        let chord = held.alt || held.super_key || held.hyper || held.meta;
        Some(if self.state.caps_lock && !chord {
            flip_case(shifted)
        } else {
            shifted
        })
    }
}

/// The only character of a case mapping; a longer mapping has no single key.
fn only(mut mapped: impl Iterator<Item = char>) -> Option<char> {
    let first = mapped.next()?;
    mapped.next().is_none().then_some(first)
}

fn upper(ch: char) -> char {
    only(ch.to_uppercase()).unwrap_or(ch)
}

/// The other case of a letter whose two cases map to each other.
fn flip_case(ch: char) -> char {
    let (up, low) = (only(ch.to_uppercase()), only(ch.to_lowercase()));
    match (up, low) {
        (Some(up), _) if up != ch && only(up.to_lowercase()) == Some(ch) => up,
        (_, Some(low)) if low != ch && only(low.to_uppercase()) == Some(ch) => low,
        _ => ch,
    }
}

impl Key {
    /// The press a frontend reports for this key. The engine's normalizer
    /// maps it back to the same key (checked for every variant in
    /// `strop-engine`'s `input::frontend` tests).
    pub fn event(self) -> KeyEvent {
        let control = |letter: char| {
            let mut event = KeyEvent::press(KeyCode::Char(letter));
            event.modifiers.control = true;
            event
        };
        let plain = |code: KeyCode| KeyEvent::press(code);
        match self {
            Self::Char(c) => plain(KeyCode::Char(c)),
            Self::Esc => plain(KeyCode::Escape),
            Self::Enter => plain(KeyCode::Enter),
            Self::Backspace => plain(KeyCode::Backspace),
            Self::Up => plain(KeyCode::Up),
            Self::Down => plain(KeyCode::Down),
            Self::Left => plain(KeyCode::Left),
            Self::Right => plain(KeyCode::Right),
            Self::Home => plain(KeyCode::Home),
            Self::End => plain(KeyCode::End),
            Self::PageUp => plain(KeyCode::PageUp),
            Self::PageDown => plain(KeyCode::PageDown),
            Self::Delete => plain(KeyCode::Delete),
            Self::Tab => plain(KeyCode::Tab),
            Self::Backtab => plain(KeyCode::BackTab),
            Self::CtrlC => control('c'),
            Self::CtrlD => control('d'),
            Self::CtrlR => control('r'),
            Self::CtrlO => control('o'),
            Self::CtrlSpace => control(' '),
            Self::CtrlN => control('n'),
            Self::CtrlP => control('p'),
            Self::CtrlY => control('y'),
            Self::CtrlE => control('e'),
            Self::CtrlW => control('w'),
            Self::CtrlA => control('a'),
            Self::CtrlX => control('x'),
            Self::CtrlU => control('u'),
            Self::CtrlF => control('f'),
            Self::CtrlB => control('b'),
            Self::CtrlCaret => control('6'),
            Self::CtrlV => control('v'),
            Self::CtrlL => control('l'),
            Self::CtrlT => control('t'),
            Self::CtrlQ => control('q'),
            Self::CtrlS => control('s'),
            Self::CtrlZ => control('z'),
            Self::Alt(c) => {
                let mut event = KeyEvent::press(KeyCode::Char(c));
                event.modifiers.alt = true;
                event
            }
        }
    }
}

/// A mouse button (mouse RFC).
#[tauten::persisted]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// A wheel turn: `Up` shows earlier lines, `Down` later ones; `Left` and
/// `Right` scroll sideways.
#[tauten::persisted]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wheel {
    Up,
    Down,
    Left,
    Right,
}

/// What the pointer did.
#[tauten::persisted]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseKind {
    Press(MouseButton),
    /// The pointer moved with the button held.
    Drag(MouseButton),
    Release(MouseButton),
    Wheel(Wheel),
}

/// One mouse report, decoded where the bytes are read. `column` and `row`
/// are zero-based screen cells; `clicks` (1, 2 or 3) counts presses of the
/// same button on the same cell in quick succession, so the engine never
/// reads a clock and a recorded session replays exactly.
#[tauten::persisted]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MouseEvent {
    pub kind: MouseKind,
    pub column: u16,
    pub row: u16,
    pub modifiers: Modifiers,
    pub clicks: u8,
}

#[tauten::persisted]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    Key(KeyEvent),
    /// Committed text, not a physical-key reconstruction or IME preedit.
    /// Lowered scalar-by-scalar as `Key::Char(ch)` in the active mode: in
    /// Insert mode each scalar inserts in order inside the current insert undo
    /// group; in Normal mode each scalar dispatches as a Normal character key
    /// (unmapped non-ASCII scalars are no-ops).
    Text(String),
    Paste(String),
    Mouse(MouseEvent),
}

#[cfg(test)]
mod typed_tests;
