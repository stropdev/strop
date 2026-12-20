//! GPUI reports a printable down *and* a subsequent commit. Only the
//! commit supplies its scalar. Remember that scalar for the matching up.
#[cfg(test)]
mod tests;
use gpui::{KeyDownEvent, Keystroke};
use std::collections::HashMap;
use strop_bridge::input::{Input, KeyCode as Code, KeyEvent, KeyKind, Modifiers};

#[derive(Default)]
pub struct Keys {
    pending: Option<(String, KeyKind)>,
    dead: bool,
    held: HashMap<String, KeyEvent>,
}
/// Window-manager chords: Alt plus one of these keys belongs to Windows
/// (`DefWindowProc`: Alt+F4 closes, Alt+Space opens the window menu). They
/// are never bridge input and their propagation is not stopped, so GPUI's
/// message loop hands them on (`translate_accelerator` only consumes a
/// key-down whose handler stopped propagation). Keep docs/gui.md in step.
const WINDOW_CHORDS: [&str; 2] = ["f4", "space"];
/// True for a reserved chord. Ctrl or Win with the key is not one.
pub fn reserved(k: &Keystroke) -> bool {
    let m = k.modifiers;
    m.alt && !m.control && !m.platform && WINDOW_CHORDS.contains(&k.key.as_str())
}
fn special(name: &str, shift: bool) -> Option<Code> {
    Some(match name {
        "up" => Code::Up,
        "down" => Code::Down,
        "left" => Code::Left,
        "right" => Code::Right,
        "home" => Code::Home,
        "end" => Code::End,
        "pageup" => Code::PageUp,
        "pagedown" => Code::PageDown,
        "insert" => Code::Insert,
        "delete" => Code::Delete,
        "backspace" => Code::Backspace,
        "escape" => Code::Escape,
        "enter" => Code::Enter,
        "tab" if shift => Code::BackTab,
        "tab" => Code::Tab,
        "menu" => Code::Menu,
        name => Code::Function(
            name.strip_prefix('f')?
                .parse::<u8>()
                .ok()
                .filter(|n| (1..=24).contains(n))?,
        ),
    })
}
fn scalar(s: &str) -> Option<char> {
    let mut it = s.chars();
    let c = it.next()?;
    it.next().is_none().then_some(c)
}
impl Keys {
    pub fn down(&mut self, e: &KeyDownEvent) -> Option<Input> {
        let k = &e.keystroke;
        if reserved(k) {
            return None;
        }
        let m = k.modifiers;
        let modifiers = Modifiers {
            control: m.control,
            alt: m.alt,
            shift: m.shift,
            super_key: m.platform,
            ..Default::default()
        };
        let kind = if e.is_held {
            KeyKind::Repeat
        } else {
            KeyKind::Press
        };
        let code = special(&k.key, m.shift).or_else(|| {
            if !e.prefer_character_input && (m.control || m.alt || m.platform) {
                (if k.key == "space" {
                    Some(' ')
                } else {
                    scalar(&k.key)
                })
                .map(Code::Char)
            } else {
                None
            }
        });
        if let Some(code) = code {
            self.pending = None;
            self.dead = false;
            let event = KeyEvent {
                code,
                kind,
                modifiers,
                state: Default::default(),
            };
            self.held.insert(k.key.clone(), event);
            return Some(Input::Key(event));
        }
        if k.key == "space" || scalar(&k.key).is_some() {
            // Windows marks a dead key as preferring character input, but it
            // produces no WM_CHAR. The next committed result is a composition.
            if e.prefer_character_input && !(m.control || m.alt || m.platform) {
                self.dead = true;
            }
            self.pending = Some((k.key.clone(), kind));
        }
        None
    }
    pub fn commit(&mut self, text: &str) -> Option<Input> {
        if text.is_empty() {
            return None;
        }
        let pending = self.pending.take();
        if !std::mem::take(&mut self.dead)
            && let (Some((key, kind)), Some(c)) = (pending, scalar(text))
        {
            let event = KeyEvent {
                code: Code::Char(c),
                kind,
                modifiers: Default::default(),
                state: Default::default(),
            };
            self.held.insert(key, event);
            return Some(Input::Key(event));
        }
        Some(Input::Text(text.to_owned()))
    }
    /// Windows may deliver the remaining key-ups to a different window.
    pub fn deactivate(&mut self) -> impl Iterator<Item = Input> + use<> {
        std::mem::take(self).held.into_values().map(release)
    }
    pub fn up(&mut self, k: &Keystroke) -> Option<Input> {
        if self.pending.as_ref().is_some_and(|(key, _)| key == &k.key) {
            self.pending = None;
        }
        self.held.remove(&k.key).map(release)
    }
}
fn release(event: KeyEvent) -> Input {
    Input::Key(KeyEvent {
        kind: KeyKind::Release,
        ..event
    })
}
