//! Streaming script-token decoding shared by Editor::feed_text and headless.
//! Tokens retain physical modifiers until the engine selects the input owner.
//! Unknown tokens stay literal; a lone '<' never fabricates a closing '>'.
use super::{KeyCode, KeyEvent, Modifiers};

pub fn parse(text: &str) -> Keys<'_> {
    Keys {
        remaining: text,
        literal_bytes: 0,
    }
}
pub struct Keys<'a> {
    remaining: &'a str,
    literal_bytes: usize,
}
impl Iterator for Keys<'_> {
    type Item = KeyEvent;
    fn next(&mut self) -> Option<KeyEvent> {
        let ch = self.remaining.chars().next()?;
        if self.literal_bytes > 0 {
            self.remaining = &self.remaining[ch.len_utf8()..];
            self.literal_bytes -= ch.len_utf8();
            return Some(KeyEvent::press(KeyCode::Char(ch)));
        }
        if ch == '<' {
            if let Some(end) = self.remaining.find('>') {
                if let Some(key) = token(&self.remaining[1..end]) {
                    self.remaining = &self.remaining[end + 1..];
                    return Some(key);
                }
                self.literal_bytes = end;
            }
        }
        self.remaining = &self.remaining[ch.len_utf8()..];
        Some(character(ch))
    }
}

fn character(ch: char) -> KeyEvent {
    let code = match ch {
        '\x1b' => KeyCode::Escape,
        '\r' | '\n' => KeyCode::Enter,
        '\x7f' | '\x08' => KeyCode::Backspace,
        '\t' => KeyCode::Tab,
        '\0' => KeyCode::Null,
        '\x01'..='\x1a' => {
            let mut key = KeyEvent::press(KeyCode::Char(char::from(ch as u8 - 1 + b'a')));
            key.modifiers.control = true;
            return key;
        }
        '\x1c'..='\x1f' => {
            let scalar = match ch {
                '\x1c' => '\\',
                '\x1d' => ']',
                '\x1e' => '6',
                _ => '_',
            };
            let mut key = KeyEvent::press(KeyCode::Char(scalar));
            key.modifiers.control = true;
            return key;
        }
        ch => KeyCode::Char(ch),
    };
    KeyEvent::press(code)
}

fn token(mut text: &str) -> Option<KeyEvent> {
    let mut modifiers = Modifiers::default();
    while let Some((modifier, rest)) = text.split_once('-') {
        if modifier.eq_ignore_ascii_case("c") {
            modifiers.control = true;
        } else if modifier.eq_ignore_ascii_case("s") {
            modifiers.shift = true;
        } else if modifier.eq_ignore_ascii_case("a") || modifier.eq_ignore_ascii_case("m") {
            modifiers.alt = true;
        } else if modifier.eq_ignore_ascii_case("d") || modifier.eq_ignore_ascii_case("super") {
            modifiers.super_key = true;
        } else {
            break;
        }
        text = rest;
    }
    let mut code = NAMES
        .iter()
        .find(|(name, _)| text.eq_ignore_ascii_case(name))
        .map(|(_, code)| *code);
    if code.is_none() && text.starts_with(['f', 'F']) {
        code = text[1..]
            .parse::<u8>()
            .ok()
            .filter(|number| *number != 0)
            .map(KeyCode::Function);
    }
    if code.is_none() {
        let mut chars = text.chars();
        if let Some(ch) = chars.next() {
            if chars.next().is_none() && modifiers != Modifiers::default() {
                code = Some(KeyCode::Char(ch));
            }
        }
    }
    let mut code = code?;
    if code == KeyCode::Tab && modifiers.shift {
        code = KeyCode::BackTab;
    }
    if code == KeyCode::Char('^') && modifiers.control {
        code = KeyCode::Char('6');
        modifiers.shift = true;
    }
    let mut key = KeyEvent::press(code);
    key.modifiers = modifiers;
    Some(key)
}
const NAMES: &[(&str, KeyCode)] = &[
    ("esc", KeyCode::Escape),
    ("cr", KeyCode::Enter),
    ("enter", KeyCode::Enter),
    ("bs", KeyCode::Backspace),
    ("backspace", KeyCode::Backspace),
    ("space", KeyCode::Char(' ')),
    ("lt", KeyCode::Char('<')),
    ("gt", KeyCode::Char('>')),
    ("up", KeyCode::Up),
    ("down", KeyCode::Down),
    ("left", KeyCode::Left),
    ("right", KeyCode::Right),
    ("tab", KeyCode::Tab),
    ("home", KeyCode::Home),
    ("end", KeyCode::End),
    ("pageup", KeyCode::PageUp),
    ("pagedown", KeyCode::PageDown),
    ("delete", KeyCode::Delete),
    ("insert", KeyCode::Insert),
    ("null", KeyCode::Null),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, mods: &str) -> KeyEvent {
        let mut key = KeyEvent::press(code);
        key.modifiers.control = mods.contains('c');
        key.modifiers.shift = mods.contains('s');
        key.modifiers.alt = mods.contains('a');
        key.modifiers.super_key = mods.contains('d');
        key
    }

    fn keys(text: &str) -> Vec<KeyEvent> {
        parse(text).collect()
    }

    fn literal(text: &str) -> Vec<KeyEvent> {
        text.chars()
            .map(|ch| KeyEvent::press(KeyCode::Char(ch)))
            .collect()
    }

    #[test]
    fn control_characters_decode_to_their_keys() {
        for (text, want) in [
            ("\x1b", key(KeyCode::Escape, "")),
            ("\r", key(KeyCode::Enter, "")),
            ("\n", key(KeyCode::Enter, "")),
            ("\x7f", key(KeyCode::Backspace, "")),
            ("\x08", key(KeyCode::Backspace, "")),
            ("\t", key(KeyCode::Tab, "")),
            ("\0", key(KeyCode::Null, "")),
            ("\x01", key(KeyCode::Char('a'), "c")),
            ("\x02", key(KeyCode::Char('b'), "c")),
            ("\x1a", key(KeyCode::Char('z'), "c")),
            ("\x1c", key(KeyCode::Char('\\'), "c")),
            ("\x1d", key(KeyCode::Char(']'), "c")),
            ("\x1e", key(KeyCode::Char('6'), "c")),
            ("\x1f", key(KeyCode::Char('_'), "c")),
            ("\u{e9}", key(KeyCode::Char('\u{e9}'), "")),
            ("q", key(KeyCode::Char('q'), "")),
        ] {
            assert_eq!(keys(text), [want], "{text:?}");
        }
    }

    #[test]
    fn named_tokens_in_any_case() {
        for (name, code) in NAMES {
            assert_eq!(keys(&format!("<{name}>")), [key(*code, "")], "{name}");
            assert_eq!(
                keys(&format!("<{}>", name.to_uppercase())),
                [key(*code, "")],
                "{name}"
            );
        }
        assert_eq!(
            keys("a<Esc>b"),
            [
                key(KeyCode::Char('a'), ""),
                key(KeyCode::Escape, ""),
                key(KeyCode::Char('b'), ""),
            ]
        );
    }

    #[test]
    fn modifiers_stack_and_apply_to_a_single_character() {
        assert_eq!(keys("<C-a>"), [key(KeyCode::Char('a'), "c")]);
        assert_eq!(keys("<c-A>"), [key(KeyCode::Char('A'), "c")]);
        assert_eq!(keys("<S-x>"), [key(KeyCode::Char('x'), "s")]);
        assert_eq!(keys("<M-x>"), [key(KeyCode::Char('x'), "a")]);
        assert_eq!(keys("<A-x>"), [key(KeyCode::Char('x'), "a")]);
        assert_eq!(keys("<D-x>"), [key(KeyCode::Char('x'), "d")]);
        assert_eq!(keys("<super-x>"), [key(KeyCode::Char('x'), "d")]);
        assert_eq!(keys("<C-S-Left>"), [key(KeyCode::Left, "cs")]);
        assert_eq!(keys("<C-M-D-s-Up>"), [key(KeyCode::Up, "csad")]);
        assert_eq!(keys("<S-Tab>"), [key(KeyCode::BackTab, "s")]);
        assert_eq!(keys("<C-Tab>"), [key(KeyCode::Tab, "c")]);
        assert_eq!(keys("<Tab>"), [key(KeyCode::Tab, "")]);
        assert_eq!(keys("<C-^>"), [key(KeyCode::Char('6'), "cs")]);
        assert_eq!(keys("<S-^>"), [key(KeyCode::Char('^'), "s")]);
        assert_eq!(keys("<C-lt>"), [key(KeyCode::Char('<'), "c")]);
    }

    #[test]
    fn function_keys_need_a_nonzero_number() {
        assert_eq!(keys("<F1>"), [key(KeyCode::Function(1), "")]);
        assert_eq!(keys("<f12>"), [key(KeyCode::Function(12), "")]);
        assert_eq!(keys("<C-F5>"), [key(KeyCode::Function(5), "c")]);
        assert_eq!(keys("<F255>"), [key(KeyCode::Function(255), "")]);
        for text in ["<F0>", "<F>", "<F256>", "<Fx>", "<F-1>"] {
            assert_eq!(keys(text), literal(text), "{text}");
        }
    }

    #[test]
    fn what_is_not_a_token_stays_literal_to_its_end() {
        for text in [
            "<foo>", "<>", "<x>", "<C->", "<C-foo>", "<foo-x>", "<", "a<", "<a", ">", "<<>",
            "<\u{e9}>", "<S->",
        ] {
            assert_eq!(keys(text), literal(text), "{text:?}");
        }
        // the literal run ends at the '>' that closed the failed token
        assert_eq!(
            keys("<foo><Esc>"),
            [literal("<foo>"), vec![key(KeyCode::Escape, "")]].concat()
        );
        assert_eq!(
            keys("<\u{e9}>x"),
            [literal("<\u{e9}>"), literal("x")].concat()
        );
        // a token inside a failed one is not read
        assert_eq!(keys("<a<Esc>>"), literal("<a<Esc>>"));
        // a failed token reads on to the first '>', whatever lies inside it
        assert_eq!(keys("<a b"), literal("<a b"));
        assert_eq!(keys("<x <Esc>"), literal("<x <Esc>"));
    }
}
