//! Declarative, recursion-free `[keys.{normal,visual,insert}]` compiler (`#80`,
//! `docs/specs/user-keys.md`, invariant `KEYS-1`).
//!
//! Pure, allocation-light key-chord and right-hand-side parser/compiler with no
//! UI or host dependencies. Right-hand sides compile to `Unbind`, a verified
//! built-in `Command`, or a canonical `Macro` key sequence evaluated strictly
//! against the built-in keymap (`noremap`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use strop_core::frontend_input::Key;

/// Maximum number of key tokens allowed in one user chord.
pub const MAX_CHORD_LEN: usize = 4;

/// Mode bucket for user `[keys.*]` tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum KeyMode {
    Normal,
    Visual,
    Insert,
}

impl KeyMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Visual => "visual",
            Self::Insert => "insert",
        }
    }
}

/// Declarative `[keys]` configuration block in `config.toml` (`#80`).
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UserKeysConfig {
    pub normal: BTreeMap<String, String>,
    pub visual: BTreeMap<String, String>,
    pub insert: BTreeMap<String, String>,
}

impl UserKeysConfig {
    pub fn is_empty(&self) -> bool {
        self.normal.is_empty() && self.visual.is_empty() && self.insert.is_empty()
    }
}

/// One normalized key token inside a user chord or macro expansion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum KeyToken {
    Char(char),
    Space,
    Enter,
    Esc,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Ctrl(char),
    Alt(char),
}

impl KeyToken {
    /// Convert to a `strop_core::frontend_input::Key`, if representable.
    pub fn to_key(self) -> Option<Key> {
        Some(match self {
            Self::Char(c) => Key::Char(c),
            Self::Space => Key::Char(' '),
            Self::Enter => Key::Enter,
            Self::Esc => Key::Esc,
            Self::Tab => Key::Tab,
            Self::BackTab => Key::Backtab,
            Self::Backspace => Key::Backspace,
            Self::Delete => Key::Delete,
            Self::Up => Key::Up,
            Self::Down => Key::Down,
            Self::Left => Key::Left,
            Self::Right => Key::Right,
            Self::Home => Key::Home,
            Self::End => Key::End,
            Self::PageUp => Key::PageUp,
            Self::PageDown => Key::PageDown,
            Self::Ctrl(c) => match c.to_ascii_lowercase() {
                'a' => Key::CtrlA,
                'b' => Key::CtrlB,
                'c' => Key::CtrlC,
                'd' => Key::CtrlD,
                'e' => Key::CtrlE,
                'f' => Key::CtrlF,
                'l' => Key::CtrlL,
                'n' => Key::CtrlN,
                'o' => Key::CtrlO,
                'p' => Key::CtrlP,
                'q' => Key::CtrlQ,
                'r' => Key::CtrlR,
                's' => Key::CtrlS,
                't' => Key::CtrlT,
                'u' => Key::CtrlU,
                'v' => Key::CtrlV,
                'w' => Key::CtrlW,
                'x' => Key::CtrlX,
                'y' => Key::CtrlY,
                'z' => Key::CtrlZ,
                ' ' => Key::CtrlSpace,
                '^' | '6' => Key::CtrlCaret,
                _ => return None,
            },
            Self::Alt(c) => Key::Alt(c.to_ascii_lowercase()),
        })
    }

    /// Convert a live `Key` into a `KeyToken` for chord matching.
    pub fn from_key(key: Key) -> Option<Self> {
        Some(match key {
            Key::Char(' ') => Self::Space,
            Key::Char(c) => Self::Char(c),
            Key::Enter => Self::Enter,
            Key::Esc => Self::Esc,
            Key::Tab => Self::Tab,
            Key::Backtab => Self::BackTab,
            Key::Backspace => Self::Backspace,
            Key::Delete => Self::Delete,
            Key::Up => Self::Up,
            Key::Down => Self::Down,
            Key::Left => Self::Left,
            Key::Right => Self::Right,
            Key::Home => Self::Home,
            Key::End => Self::End,
            Key::PageUp => Self::PageUp,
            Key::PageDown => Self::PageDown,
            Key::CtrlA => Self::Ctrl('a'),
            Key::CtrlB => Self::Ctrl('b'),
            Key::CtrlC => Self::Ctrl('c'),
            Key::CtrlD => Self::Ctrl('d'),
            Key::CtrlE => Self::Ctrl('e'),
            Key::CtrlF => Self::Ctrl('f'),
            Key::CtrlL => Self::Ctrl('l'),
            Key::CtrlN => Self::Ctrl('n'),
            Key::CtrlO => Self::Ctrl('o'),
            Key::CtrlP => Self::Ctrl('p'),
            Key::CtrlQ => Self::Ctrl('q'),
            Key::CtrlR => Self::Ctrl('r'),
            Key::CtrlS => Self::Ctrl('s'),
            Key::CtrlT => Self::Ctrl('t'),
            Key::CtrlU => Self::Ctrl('u'),
            Key::CtrlV => Self::Ctrl('v'),
            Key::CtrlW => Self::Ctrl('w'),
            Key::CtrlX => Self::Ctrl('x'),
            Key::CtrlY => Self::Ctrl('y'),
            Key::CtrlZ => Self::Ctrl('z'),
            Key::CtrlSpace => Self::Ctrl(' '),
            Key::CtrlCaret => Self::Ctrl('^'),
            Key::Alt(c) => Self::Alt(c.to_ascii_lowercase()),
        })
    }

    /// Key notation matching strop's keymap/card display (`space`, `ctrl-s`, `esc`, etc.).
    pub fn display(self) -> String {
        match self {
            Self::Char(c) => c.to_string(),
            Self::Space => "space".into(),
            Self::Enter => "enter".into(),
            Self::Esc => "esc".into(),
            Self::Tab => "tab".into(),
            Self::BackTab => "s-tab".into(),
            Self::Backspace => "bs".into(),
            Self::Delete => "del".into(),
            Self::Up => "up".into(),
            Self::Down => "down".into(),
            Self::Left => "left".into(),
            Self::Right => "right".into(),
            Self::Home => "home".into(),
            Self::End => "end".into(),
            Self::PageUp => "pgup".into(),
            Self::PageDown => "pgdn".into(),
            Self::Ctrl(' ') => "ctrl-space".into(),
            Self::Ctrl(c) => format!("ctrl-{c}"),
            Self::Alt(c) => format!("alt-{c}"),
        }
    }
}

/// What a user key binding resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyTarget {
    /// `"none"`: unbind this key.
    Unbind,
    /// A verified canonical built-in command name or `Binding::id`.
    Command(String),
    /// A non-recursive (`noremap`) key sequence.
    Macro(Vec<KeyToken>),
}

/// One validated, compiled user key binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledBinding {
    pub chord: Vec<KeyToken>,
    pub target: KeyTarget,
    pub raw_rhs: String,
}

impl CompiledBinding {
    pub fn chord_display(&self) -> String {
        self.chord
            .iter()
            .map(|t| t.display())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Result of looking up a typed key buffer against one mode's user bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChordMatch<'a> {
    /// Exact match with no longer chord sharing this prefix.
    Exact(&'a CompiledBinding),
    /// Matches a strict prefix of at least one chord (wait for next key).
    Prefix,
    /// Matches no user chord.
    None,
}

/// Compiled per-mode user key bindings.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CompiledUserKeys {
    normal: Vec<CompiledBinding>,
    visual: Vec<CompiledBinding>,
    insert: Vec<CompiledBinding>,
}

/// Parse one single key token (`Space`, `C-s`, `ctrl-s`, `<C-s>`, `<Esc>`, `<CR>`, `;`, ...).
pub fn parse_key_token(raw: &str) -> Result<KeyToken, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty key token".into());
    }
    let inner = if trimmed.starts_with('<') && trimmed.ends_with('>') && trimmed.len() >= 3 {
        &trimmed[1..trimmed.len() - 1]
    } else if trimmed.starts_with('<') || (trimmed.len() > 1 && trimmed.ends_with('>')) {
        return Err(format!("malformed key token `{trimmed}`"));
    } else {
        trimmed
    };

    let lower = inner.to_ascii_lowercase();
    let tok = match lower.as_str() {
        "space" | "spc" => KeyToken::Space,
        "cr" | "enter" | "ret" | "return" => KeyToken::Enter,
        "esc" | "escape" => KeyToken::Esc,
        "tab" => KeyToken::Tab,
        "s-tab" | "backtab" => KeyToken::BackTab,
        "bs" | "backspace" => KeyToken::Backspace,
        "del" | "delete" => KeyToken::Delete,
        "up" => KeyToken::Up,
        "down" => KeyToken::Down,
        "left" => KeyToken::Left,
        "right" => KeyToken::Right,
        "home" => KeyToken::Home,
        "end" => KeyToken::End,
        "pageup" | "pgup" => KeyToken::PageUp,
        "pagedown" | "pgdn" => KeyToken::PageDown,
        "c-space" | "ctrl-space" => KeyToken::Ctrl(' '),
        _ => {
            if let Some(rest) = lower
                .strip_prefix("c-")
                .or_else(|| lower.strip_prefix("ctrl-"))
            {
                let mut chars = rest.chars();
                let Some(c) = chars.next() else {
                    return Err(format!("missing key after modifier in `{trimmed}`"));
                };
                if chars.next().is_some() {
                    return Err(format!("unsupported control key `{trimmed}`"));
                }
                let tok = KeyToken::Ctrl(c);
                if tok.to_key().is_none() {
                    return Err(format!("unsupported control key `{trimmed}`"));
                }
                return Ok(tok);
            }
            if let Some(rest) = lower
                .strip_prefix("m-")
                .or_else(|| lower.strip_prefix("alt-"))
                .or_else(|| lower.strip_prefix("a-"))
            {
                let mut chars = rest.chars();
                let Some(c) = chars.next() else {
                    return Err(format!("missing key after modifier in `{trimmed}`"));
                };
                if chars.next().is_some() {
                    return Err(format!("unsupported alt key `{trimmed}`"));
                }
                let tok = KeyToken::Alt(c);
                if tok.to_key().is_none() {
                    return Err(format!("unsupported alt key `{trimmed}`"));
                }
                return Ok(tok);
            }
            let mut chars = inner.chars();
            let Some(c) = chars.next() else {
                return Err(format!("empty key token `{trimmed}`"));
            };
            if chars.next().is_some() {
                return Err(format!("unknown key token `{trimmed}`"));
            }
            if c == ' ' {
                KeyToken::Space
            } else {
                KeyToken::Char(c)
            }
        }
    };
    Ok(tok)
}

/// Parse a left-hand chord string (whitespace-separated key tokens, 1..=4 keys).
pub fn parse_chord(spec: &str) -> Result<Vec<KeyToken>, String> {
    let tokens: Vec<&str> = spec.split_whitespace().collect();
    if tokens.is_empty() {
        return Err("key chord cannot be empty".into());
    }
    if tokens.len() > MAX_CHORD_LEN {
        return Err(format!(
            "key chord `{spec}` exceeds maximum length of {MAX_CHORD_LEN} keys"
        ));
    }
    tokens.into_iter().map(parse_key_token).collect()
}

/// Parse a right-hand macro sequence like `":w<CR>"`, `"<Esc>"`, `"g$"`, `":"`.
pub fn parse_macro(rhs: &str) -> Result<Vec<KeyToken>, String> {
    if rhs.is_empty() {
        return Err("macro target cannot be empty".into());
    }
    let mut out = Vec::new();
    let mut rest = rhs;
    while !rest.is_empty() {
        if rest.starts_with('<') {
            let Some(end) = rest.find('>') else {
                return Err(format!("unclosed `<` in macro `{rhs}`"));
            };
            let tok = parse_key_token(&rest[..=end])?;
            out.push(tok);
            rest = &rest[end + 1..];
        } else {
            let ch = rest
                .chars()
                .next()
                .ok_or_else(|| "empty macro".to_owned())?;
            out.push(if ch == ' ' {
                KeyToken::Space
            } else {
                KeyToken::Char(ch)
            });
            rest = &rest[ch.len_utf8()..];
        }
    }
    if out.is_empty() {
        return Err("macro target cannot be empty".into());
    }
    Ok(out)
}

fn looks_like_command_name(rhs: &str) -> bool {
    if rhs.starts_with(':') || rhs.starts_with('<') || rhs.contains(char::is_whitespace) {
        return false;
    }
    if rhs.contains('_') || (rhs.contains('-') && rhs.len() >= 4) {
        return rhs
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    }
    rhs.len() >= 4 && rhs.chars().all(|c| c.is_ascii_lowercase())
}

/// Parse and validate a right-hand target string against `known_commands`.
pub fn parse_target(rhs: &str, known_commands: &[&str]) -> Result<KeyTarget, String> {
    let trimmed = rhs.trim();
    if trimmed.is_empty() {
        return Err("binding target cannot be empty".into());
    }
    if trimmed.eq_ignore_ascii_case("none") {
        return Ok(KeyTarget::Unbind);
    }
    if known_commands.contains(&trimmed) {
        return Ok(KeyTarget::Command(trimmed.to_owned()));
    }
    if looks_like_command_name(trimmed) {
        return Err(format!("unknown command `{trimmed}`"));
    }
    parse_macro(trimmed).map(KeyTarget::Macro)
}

impl CompiledUserKeys {
    /// Compile all three mode tables independently. Invalid entries are skipped
    /// and reported in the returned warnings list while valid bindings and
    /// defaults stay active (`KEYS-1`).
    pub fn compile(config: &UserKeysConfig, known_commands: &[&str]) -> (Self, Vec<String>) {
        let mut warnings = Vec::new();
        let compile_table =
            |mode: KeyMode, table: &BTreeMap<String, String>, warnings: &mut Vec<String>| {
                let mut entries = Vec::new();
                for (lhs, rhs) in table {
                    let chord = match parse_chord(lhs) {
                        Ok(c) => c,
                        Err(err) => {
                            warnings.push(format!("keys.{}.{lhs:?}: {err}", mode.label()));
                            continue;
                        }
                    };
                    if mode == KeyMode::Insert && chord.len() > 2 {
                        warnings.push(format!(
                            "keys.insert.{lhs:?}: insert chords support at most 2 keys"
                        ));
                        continue;
                    }
                    let target = match parse_target(rhs, known_commands) {
                        Ok(t) => t,
                        Err(err) => {
                            warnings.push(format!("keys.{}.{lhs:?}: {err}", mode.label()));
                            continue;
                        }
                    };
                    entries.push(CompiledBinding {
                        chord,
                        target,
                        raw_rhs: rhs.clone(),
                    });
                }
                entries
            };

        let normal = compile_table(KeyMode::Normal, &config.normal, &mut warnings);
        let visual = compile_table(KeyMode::Visual, &config.visual, &mut warnings);
        let insert = compile_table(KeyMode::Insert, &config.insert, &mut warnings);
        (
            Self {
                normal,
                visual,
                insert,
            },
            warnings,
        )
    }

    pub fn is_empty(&self) -> bool {
        self.normal.is_empty() && self.visual.is_empty() && self.insert.is_empty()
    }

    pub fn bindings(&self, mode: KeyMode) -> &[CompiledBinding] {
        match mode {
            KeyMode::Normal => &self.normal,
            KeyMode::Visual => &self.visual,
            KeyMode::Insert => &self.insert,
        }
    }

    /// Match a typed key buffer against `mode`'s compiled bindings.
    pub fn match_chord(&self, mode: KeyMode, buf: &[KeyToken]) -> ChordMatch<'_> {
        if buf.is_empty() {
            return ChordMatch::None;
        }
        let mut exact = None;
        let mut has_longer = false;
        for binding in self.bindings(mode) {
            if binding.chord.starts_with(buf) {
                if binding.chord.len() == buf.len() {
                    exact = Some(binding);
                } else {
                    has_longer = true;
                }
            }
        }
        if has_longer {
            ChordMatch::Prefix
        } else if let Some(binding) = exact {
            ChordMatch::Exact(binding)
        } else {
            ChordMatch::None
        }
    }

    /// Return an exact match even if longer chords exist (used when flushing).
    pub fn exact(&self, mode: KeyMode, buf: &[KeyToken]) -> Option<&CompiledBinding> {
        self.bindings(mode).iter().find(|b| b.chord == buf)
    }

    /// Direct children under `prefix` for pending-key card introspection (`0003 §5.7`).
    pub fn children_of(
        &self,
        mode: KeyMode,
        prefix: &[KeyToken],
    ) -> Vec<(String, &CompiledBinding)> {
        let mut out = Vec::new();
        for binding in self.bindings(mode) {
            if binding.chord.len() > prefix.len() && binding.chord.starts_with(prefix) {
                let next_key = binding.chord[prefix.len()].display();
                out.push((next_key, binding));
            }
        }
        out
    }

    /// Whether `chord` is explicitly unbound (`"none"`) in `mode`.
    pub fn is_unbound(&self, mode: KeyMode, chord: &[KeyToken]) -> bool {
        self.bindings(mode)
            .iter()
            .any(|b| b.chord == chord && b.target == KeyTarget::Unbind)
    }
}
