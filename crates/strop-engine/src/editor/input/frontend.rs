//! Editor normalization runs only after the engine has selected the input owner.
//! The native frontend must preserve modifiers and releases for other owners.
use crate::editor::Editor;
use strop_core::frontend_input::Key;
use strop_core::frontend_input::{Input, KeyCode, KeyEvent, KeyKind};

impl Editor {
    pub(crate) fn handle_frontend_input(&mut self, input: Input) {
        self.cmdline.ex.interrupt.take_key(&input);
        if matches!(&input, Input::Key(key) if key.kind != KeyKind::Press) {
            self.terminals.keyboard = strop_terminal::model::SUPPORTED_KEYBOARD_FLAGS;
        }
        // the pointer is the editor's: reports reach no terminal program (#361)
        if self.terminal_owns_input() && !matches!(input, Input::Mouse(_)) {
            self.feed_terminal(input);
            return;
        }
        match input {
            Input::Key(key) => {
                let chord = self.picker_alt_chord(&key);
                for key in editor_keys(key, chord).into_iter().flatten() {
                    self.handle_editor_key(key);
                }
            }
            Input::Paste(text) => {
                // tmux and xterm-style terminals send CR for a line break
                let text = if text.contains('\r') {
                    let newline = self.newline_str();
                    text.replace("\r\n", "\r").replace('\r', newline)
                } else {
                    text
                };
                self.handle_paste(text);
            }
            Input::Text(text) => {
                for ch in text.chars() {
                    self.feed(Key::Char(ch));
                }
            }
            Input::Mouse(event) => crate::editor::mouse::handle(self, event),
        }
    }
}

/// Legacy Alt also represents a coalesced Escape prefix. Preserve existing editor
/// semantics, including Esc before an unmapped base key, but never apply to PTYs.
/// A chord the focused picker binds is the one exception: it arrives whole.
fn editor_keys(mut key: KeyEvent, chord: Option<char>) -> [Option<Key>; 2] {
    if key.kind == KeyKind::Release {
        return [None, None];
    }
    if let Some(letter) = chord {
        return [Some(Key::Alt(letter)), None];
    }
    let alt = key.modifiers.alt;
    key.modifiers.alt = false;
    // Caps Lock changes what is typed, never which chord is pressed.
    key.state.caps_lock &= !alt;
    let base = editor_key(key);
    if alt {
        [Some(Key::Esc), base]
    } else {
        [base, None]
    }
}

fn editor_key(key: KeyEvent) -> Option<Key> {
    let control = key.modifiers.control;
    Some(match key.code {
        KeyCode::Char('c') if control => Key::CtrlC,
        KeyCode::Char('\x03') => Key::CtrlC,
        KeyCode::Escape => Key::Esc,
        KeyCode::Enter => Key::Enter,
        KeyCode::Char('d') if control => Key::CtrlD,
        KeyCode::Char('u') if control => Key::CtrlU,
        KeyCode::Char('f') if control => Key::CtrlF,
        KeyCode::Char('b') if control => Key::CtrlB,
        KeyCode::Char('6') if control => Key::CtrlCaret,
        KeyCode::Char('\x1e') => Key::CtrlCaret,
        KeyCode::Char('\x04') => Key::CtrlD,
        KeyCode::Char(' ') if control => Key::CtrlSpace,
        KeyCode::Null | KeyCode::Char('\0') => Key::CtrlSpace,
        KeyCode::Char('o') if control => Key::CtrlO,
        KeyCode::Char('\x0f') => Key::CtrlO,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Tab if key.modifiers.shift => Key::Backtab,
        KeyCode::Tab => Key::Tab,
        KeyCode::Char('\x12') => Key::CtrlR,
        KeyCode::Char('\x17') => Key::CtrlW,
        KeyCode::Char('\x18') => Key::CtrlX,
        KeyCode::BackTab => Key::Backtab,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Delete => Key::Delete,
        KeyCode::Char('i') if control => Key::Tab,
        KeyCode::Char('m') if control => Key::Enter,
        KeyCode::Char('[') if control => Key::Esc,
        KeyCode::Char('n') if control => Key::CtrlN,
        KeyCode::Char('p') if control => Key::CtrlP,
        KeyCode::Char('y') if control => Key::CtrlY,
        KeyCode::Char('e') if control => Key::CtrlE,
        KeyCode::Char('\x0e') => Key::CtrlN,
        KeyCode::Char('\x10') => Key::CtrlP,
        KeyCode::Char('\x19') => Key::CtrlY,
        KeyCode::Char('\x05') => Key::CtrlE,
        KeyCode::Char('r') if control => Key::CtrlR,
        KeyCode::Char('x') if control => Key::CtrlX,
        KeyCode::Char('t') if control => Key::CtrlT,
        KeyCode::Char('\x14') => Key::CtrlT,
        KeyCode::Char('l') if control => Key::CtrlL,
        KeyCode::Char('\x0c') => Key::CtrlL,
        KeyCode::Char('v') if control => Key::CtrlV,
        KeyCode::Char('\x16') => Key::CtrlV,
        KeyCode::Char('w') if control => Key::CtrlW,
        KeyCode::Char('h') if control => Key::Backspace,
        KeyCode::Char('j') if control => Key::Enter,
        KeyCode::Char('a') if control => Key::CtrlA,
        KeyCode::Char('\x01') => Key::CtrlA,
        // Any other Ctrl + letter means nothing here. It must not fall
        // through as the bare letter (Ctrl-K typing `k`, Ctrl-G moving).
        // AltGr arrives as Ctrl+Alt on some terminals: that one is text.
        KeyCode::Char(ch) if control && !key.modifiers.alt && ch.is_ascii_lowercase() => {
            return None
        }
        // Shift and Caps Lock are resolved in one place for every owner.
        KeyCode::Char(_) => Key::Char(key.typed()?),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{events::Request, Mode};
    use strop_core::frontend_input::Modifiers;
    fn send(editor: &mut Editor, code: KeyCode, alt: bool, control: bool) {
        let mut event = KeyEvent::press(code);
        event.modifiers.alt = alt;
        event.modifiers.control = control;
        editor.handle_app_event(Request::Input(Input::Key(event)));
    }
    fn send_shifted(editor: &mut Editor, ch: char) {
        let mut event = KeyEvent::press(KeyCode::Char(ch));
        event.modifiers.shift = true;
        editor.handle_app_event(Request::Input(Input::Key(event)));
    }
    #[test]
    fn a_keys_frontend_press_normalizes_back_to_the_key() {
        use Key::*;
        let keys = [
            Char('a'),
            Char('G'),
            Char('é'),
            Esc,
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
            Delete,
            Tab,
            Backtab,
            CtrlC,
            CtrlD,
            CtrlR,
            CtrlO,
            CtrlSpace,
            CtrlN,
            CtrlP,
            CtrlY,
            CtrlE,
            CtrlW,
            CtrlA,
            CtrlX,
            CtrlU,
            CtrlF,
            CtrlB,
            CtrlCaret,
            CtrlV,
            CtrlL,
            CtrlT,
        ];
        for key in keys {
            assert_eq!(editor_keys(key.event(), None), [Some(key), None], "{key:?}");
        }
        assert_eq!(
            editor_keys(Alt('r').event(), Some('r')),
            [Some(Alt('r')), None]
        );
    }
    #[test]
    fn coalesced_escape_leaves_insert_before_applying_motion() {
        let mut editor = Editor::new(strop_core::Buffer::from_text(""));
        editor.feed_text("iwritewrite");
        send(&mut editor, KeyCode::Char('h'), true, false);
        assert_eq!(editor.mode, Mode::Normal);
        assert_eq!(editor.buf().text().to_string(), "writewrite");
        assert_eq!(editor.head(), 8);
    }
    #[test]
    fn coalesced_escape_is_not_motion_specific() {
        let mut editor = Editor::new(strop_core::Buffer::from_text(""));
        editor.feed_text("iwritewrite");
        send(&mut editor, KeyCode::Char('x'), true, false);
        assert_eq!(editor.mode, Mode::Normal);
        assert_eq!(editor.buf().text().to_string(), "writewrit");
    }
    #[test]
    fn releases_do_not_edit_and_unmapped_alt_still_escapes() {
        let mut editor = Editor::new(strop_core::Buffer::from_text(""));
        editor.feed_text("iabc");
        let mut event = KeyEvent::press(KeyCode::Char('x'));
        event.kind = KeyKind::Release;
        event.modifiers.alt = true;
        editor.handle_app_event(Request::Input(Input::Key(event)));
        assert_eq!(editor.mode, Mode::Insert);
        assert_eq!(editor.buf().text().to_string(), "abc");
        send(&mut editor, KeyCode::Function(7), true, false);
        assert_eq!(editor.mode, Mode::Normal);
        assert_eq!(editor.buf().text().to_string(), "abc");
    }
    /// #433: Caps Lock reaches text, prompts and Normal commands (`j` is `J`, as in
    /// Vim), and no chord.
    #[test]
    fn caps_lock_types_capitals_everywhere_the_editor_reads_a_character() {
        fn send_locked(editor: &mut Editor, text: &str, modifiers: Modifiers) {
            for ch in text.chars() {
                let mut event = KeyEvent::press(KeyCode::Char(ch));
                event.modifiers = modifiers;
                event.state.caps_lock = true;
                editor.handle_app_event(Request::Input(Input::Key(event)));
            }
        }
        let none = Modifiers::default();
        let control = Modifiers {
            control: true,
            ..none
        };
        let mut editor = Editor::new(strop_core::Buffer::from_text("one\ntwo\n"));
        send_locked(&mut editor, "j", none);
        assert_eq!(editor.buf().text().to_string(), "one two\n");
        editor.feed_text("O");
        send_locked(&mut editor, "a1\u{e4}", none);
        assert_eq!(editor.buf().text().to_string(), "A1\u{c4}\none two\n");
        // Ctrl-W is still Ctrl-W
        send_locked(&mut editor, "w", control);
        assert_eq!(editor.buf().text().to_string(), "\none two\n");

        let mut prompt = Editor::new(strop_core::Buffer::from_text("Needle\n"));
        prompt.feed_text("/");
        send_locked(&mut prompt, "n", none);
        prompt.feed_text("eedle\r");
        assert_eq!(
            prompt.last_search().map(|search| search.query.source()),
            Some("Needle")
        );
        // a coalesced Escape, then the key: the chord is not typed text
        let alt = Modifiers { alt: true, ..none };
        assert_eq!(
            editor_keys(
                KeyEvent {
                    modifiers: alt,
                    state: strop_core::frontend_input::KeyState {
                        caps_lock: true,
                        ..Default::default()
                    },
                    ..KeyEvent::press(KeyCode::Char('h'))
                },
                None
            ),
            [Some(Key::Esc), Some(Key::Char('h'))]
        );
    }
    #[test]
    fn shifted_letters_reach_prompts_pickers_and_normal_motions() {
        let mut prompt = Editor::new(strop_core::Buffer::from_text("Needle\nneedle\n"));
        prompt.feed_text("/");
        send_shifted(&mut prompt, 'n');
        prompt.feed_text("eedle\r");
        assert_eq!(
            prompt.last_search().map(|search| search.query.source()),
            Some("Needle")
        );

        let directory = tempfile::tempdir().unwrap();
        let mut picker = Editor::new_in(
            strop_core::Buffer::from_text(""),
            directory.path().to_owned(),
        );
        picker.open_picker(strop_picker::Listing::Files);
        send_shifted(&mut picker, 'g');
        assert_eq!(picker.picker.as_ref().unwrap().picker.input.text(), "G");

        let mut normal = Editor::new(strop_core::Buffer::from_text("one\ntwo\nthree\n"));
        send_shifted(&mut normal, 'g');
        assert_eq!(normal.buf().line_of(normal.head()), 2);
    }
}
