//! Editor normalization runs only after the engine has selected the input owner.
//! The native frontend must preserve modifiers and releases for other owners.
use crate::editor::Editor;
use strop_core::frontend_input::{Input, Key, KeyCode, KeyEvent, KeyKind, KeyState, Modifiers};

impl Editor {
    pub(crate) fn handle_frontend_input(&mut self, input: Input) {
        self.cmdline.ex.interrupt.take_key(&input);
        match input {
            Input::Key(key) => {
                let chord = self.picker_alt_chord(&key).or_else(|| {
                    (self.picker.active.is_none()
                        && matches!(
                            self.world.mode,
                            crate::editor::Mode::Visual
                                | crate::editor::Mode::VisualLine
                                | crate::editor::Mode::VisualBlock
                        )
                        && key.modifiers.alt
                        && !key.modifiers.control)
                        .then_some(key.code)
                        .and_then(|code| match code {
                            KeyCode::Char(letter @ ('o' | 'i')) => Some(letter),
                            _ => None,
                        })
                });
                for key in editor_key(key, chord).into_iter().flatten() {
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
fn editor_key(key: KeyEvent, chord: Option<char>) -> [Option<Key>; 2] {
    let Modifiers {
        shift,
        control,
        alt,
        super_key,
        hyper,
        meta,
    } = key.modifiers;
    // KeyCode already identifies the key. KeyEvent::typed handles Caps Lock,
    // including its suppression on chords. Account for every new state here.
    let KeyState {
        keypad: _,
        caps_lock: _,
        num_lock: _,
    } = key.state;
    if key.kind == KeyKind::Release || super_key || hyper || meta {
        return [None, None];
    }
    if let Some(letter) = chord {
        return [Some(Key::Alt(letter)), None];
    }
    let base = base_key(key, shift, control);
    if alt {
        [Some(Key::Esc), base]
    } else {
        [base, None]
    }
}

fn base_key(key: KeyEvent, shift: bool, control: bool) -> Option<Key> {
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
        KeyCode::Tab if shift => Key::Backtab,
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
        KeyCode::Char('q') if control => Key::CtrlQ,
        KeyCode::Char('\x11') => Key::CtrlQ,
        KeyCode::Char('s') if control => Key::CtrlS,
        KeyCode::Char('\x13') => Key::CtrlS,
        KeyCode::Char('z') if control => Key::CtrlZ,
        KeyCode::Char('\x1a') => Key::CtrlZ,
        // Any other Ctrl + letter means nothing here. It must not fall
        // through as the bare letter (Ctrl-K typing `k`, Ctrl-G moving).
        KeyCode::Char(ch) if control && ch.is_ascii_lowercase() => return None,
        // Shift and Caps Lock are resolved in one place for every owner.
        KeyCode::Char(_) => Key::Char(key.typed()?),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{events::Request, Mode};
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
            CtrlQ,
            CtrlS,
            CtrlZ,
        ];
        for key in keys {
            assert_eq!(editor_key(key.event(), None), [Some(key), None], "{key:?}");
        }
        assert_eq!(
            editor_key(Alt('r').event(), Some('r')),
            [Some(Alt('r')), None]
        );
    }
    #[test]
    fn all_modifier_combinations_drop_system_chords_before_alt_or_control() {
        for bits in 0u8..64 {
            let modifiers = Modifiers {
                shift: bits & 1 != 0,
                alt: bits & 2 != 0,
                control: bits & 4 != 0,
                super_key: bits & 8 != 0,
                hyper: bits & 16 != 0,
                meta: bits & 32 != 0,
            };
            for (code, plain, shifted, controlled) in [
                (
                    KeyCode::Char('x'),
                    Key::Char('x'),
                    Key::Char('X'),
                    Key::CtrlX,
                ),
                (
                    KeyCode::Char('1'),
                    Key::Char('1'),
                    Key::Char('1'),
                    Key::Char('1'),
                ),
                (KeyCode::Tab, Key::Tab, Key::Backtab, Key::Tab),
            ] {
                let mut event = KeyEvent::press(code);
                event.modifiers = modifiers;
                let base = if modifiers.control && code != KeyCode::Tab {
                    controlled
                } else if modifiers.shift {
                    shifted
                } else {
                    plain
                };
                let expected = if bits >= 8 {
                    [None, None]
                } else if modifiers.alt {
                    [Some(Key::Esc), Some(base)]
                } else {
                    [Some(base), None]
                };
                for kind in [KeyKind::Press, KeyKind::Repeat] {
                    event.kind = kind;
                    assert_eq!(editor_key(event, None), expected, "{event:?}");
                }
            }
            if modifiers.alt && !modifiers.control {
                let mut event = KeyEvent::press(KeyCode::Char('r'));
                event.modifiers = modifiers;
                let bound = (bits < 8).then_some(Key::Alt('r'));
                assert_eq!(editor_key(event, Some('r')), [bound, None]);
            }
            let mut event = KeyEvent::press(KeyCode::Char('c'));
            event.modifiers = modifiers;
            assert_eq!(
                crate::editor::interrupt::is_interrupt(&Input::Key(event)),
                modifiers.control && bits < 8
            );
        }
    }

    #[test]
    fn coalesced_escape_leaves_insert_before_applying_motion() {
        let mut editor = Editor::new(strop_core::Buffer::from_text(""));
        editor.feed_text("iwritewrite");
        send(&mut editor, KeyCode::Char('h'), true, false);
        assert_eq!(editor.world.mode, Mode::Normal);
        assert_eq!(editor.buf().text().to_string(), "writewrite");
        assert_eq!(editor.head(), 8);
    }
    #[test]
    fn coalesced_escape_is_not_motion_specific() {
        let mut editor = Editor::new(strop_core::Buffer::from_text(""));
        editor.feed_text("iwritewrite");
        send(&mut editor, KeyCode::Char('x'), true, false);
        assert_eq!(editor.world.mode, Mode::Normal);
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
        assert_eq!(editor.world.mode, Mode::Insert);
        assert_eq!(editor.buf().text().to_string(), "abc");
        send(&mut editor, KeyCode::Function(7), true, false);
        assert_eq!(editor.world.mode, Mode::Normal);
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
            editor_key(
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
        assert_eq!(
            picker
                .picker
                .active
                .as_ref()
                .unwrap()
                .picker
                .inputs
                .search
                .text(),
            "G"
        );

        let mut normal = Editor::new(strop_core::Buffer::from_text("one\ntwo\nthree\n"));
        send_shifted(&mut normal, 'g');
        assert_eq!(normal.buf().line_of(normal.head()), 2);
    }

    #[test]
    fn multi_codepoint_text_commits_land_and_undo_as_one_insert_run() {
        let cases = [
            ("hangul", "한글"),
            ("zwj_family", "👨‍👩‍👧‍👦"),
            ("combining", "e\u{0301}"),
        ];
        for (label, commit) in cases {
            let mut editor = Editor::new(strop_core::Buffer::from_text("ab\n"));
            editor.feed_text("a");
            assert_eq!(editor.world.mode, Mode::Insert);
            editor.handle_app_event(Request::Input(Input::Text(commit.to_owned())));
            let expected = format!("a{commit}b\n");
            assert_eq!(
                editor.buf().text().to_string(),
                expected,
                "{label}: committed text must land verbatim"
            );
            assert_eq!(
                editor.head(),
                1 + commit.len(),
                "{label}: insert cursor must sit immediately after committed text"
            );
            // Leaving Insert mode and undoing rolls back the entire insert run in one step.
            editor.feed(Key::Esc);
            assert_eq!(editor.world.mode, Mode::Normal);
            editor.feed(Key::Char('u'));
            assert_eq!(
                editor.buf().text().to_string(),
                "ab\n",
                "{label}: single undo must revert the whole insert run"
            );
            // Redo restores the full multi-codepoint commit whole.
            editor.feed(Key::CtrlR);
            assert_eq!(
                editor.buf().text().to_string(),
                expected,
                "{label}: redo must restore the committed text"
            );
        }
    }

    #[test]
    fn normal_mode_multi_scalar_text_feeds_each_char_in_order() {
        // ASCII Normal-mode command sequence committed as one Input::Text runs each char.
        let mut editor = Editor::new(strop_core::Buffer::from_text("alpha beta\n"));
        editor.handle_app_event(Request::Input(Input::Text("dw".into())));
        assert_eq!(editor.world.mode, Mode::Normal);
        assert_eq!(editor.buf().text().to_string(), "beta\n");

        // Unmapped non-ASCII multi-codepoint commits in Normal mode are harmless no-ops.
        for commit in ["한글", "👨‍👩‍👧‍👦", "e\u{0301}"] {
            editor.handle_app_event(Request::Input(Input::Text(commit.to_owned())));
            assert_eq!(editor.world.mode, Mode::Normal);
            assert_eq!(editor.buf().text().to_string(), "beta\n");
        }
    }

    fn bounded_key_codes() -> Vec<KeyCode> {
        use strop_core::frontend_input::{MediaKey, ModifierKey};
        let mut codes: Vec<KeyCode> = (0u8..=127).map(|b| KeyCode::Char(char::from(b))).collect();
        codes.extend([
            KeyCode::Char('é'),
            KeyCode::Char('É'),
            KeyCode::Char('ß'),
            KeyCode::Char('中'),
            KeyCode::Char('🦀'),
            KeyCode::Escape,
            KeyCode::Enter,
            KeyCode::Backspace,
            KeyCode::Tab,
            KeyCode::BackTab,
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::Delete,
            KeyCode::Insert,
            KeyCode::Null,
            KeyCode::CapsLock,
            KeyCode::ScrollLock,
            KeyCode::NumLock,
            KeyCode::PrintScreen,
            KeyCode::Pause,
            KeyCode::Menu,
            KeyCode::KeypadBegin,
            KeyCode::Function(1),
            KeyCode::Function(12),
            KeyCode::Media(MediaKey::Play),
            KeyCode::Modifier(ModifierKey::LeftControl),
        ]);
        codes
    }

    fn check_key_lowering_caps_lock_chord_invariant(
        lower: impl Fn(KeyEvent, Option<char>) -> [Option<Key>; 2],
    ) -> Result<(), String> {
        let codes = bounded_key_codes();
        for bits in 0u8..64 {
            let modifiers = Modifiers {
                shift: bits & 1 != 0,
                alt: bits & 2 != 0,
                control: bits & 4 != 0,
                super_key: bits & 8 != 0,
                hyper: bits & 16 != 0,
                meta: bits & 32 != 0,
            };
            let is_chord = modifiers.control
                || modifiers.alt
                || modifiers.super_key
                || modifiers.hyper
                || modifiers.meta;
            for kind in [KeyKind::Press, KeyKind::Repeat, KeyKind::Release] {
                for state_bits in 0u8..4 {
                    let base_state = KeyState {
                        keypad: state_bits & 1 != 0,
                        num_lock: state_bits & 2 != 0,
                        caps_lock: false,
                    };
                    let caps_state = KeyState {
                        caps_lock: true,
                        ..base_state
                    };
                    for &code in &codes {
                        for chord in [None, Some('r')] {
                            let plain = KeyEvent {
                                code,
                                modifiers,
                                kind,
                                state: base_state,
                            };
                            let with_caps = KeyEvent {
                                state: caps_state,
                                ..plain
                            };
                            let out_plain = lower(plain, chord);
                            let out_caps = lower(with_caps, chord);
                            let drop_event = kind == KeyKind::Release
                                || modifiers.super_key
                                || modifiers.hyper
                                || modifiers.meta;
                            if drop_event && (out_plain != [None, None] || out_caps != [None, None])
                            {
                                return Err(format!(
                                    "release/system chord must drop: {plain:?} -> {out_plain:?} / {out_caps:?}"
                                ));
                            }
                            if is_chord {
                                if out_plain != out_caps {
                                    return Err(format!(
                                        "caps_lock altered chord {plain:?} (chord={chord:?}): {out_plain:?} vs {out_caps:?}"
                                    ));
                                }
                                if plain.typed() != with_caps.typed() {
                                    return Err(format!(
                                        "caps_lock altered KeyEvent::typed() on chord {plain:?}: {:?} vs {:?}",
                                        plain.typed(),
                                        with_caps.typed()
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Bounded check (#1029 — bounded, not proved): exhaustive over all 64
    /// `Modifiers` combinations × 3 `KeyKind`s × 8 `KeyState` combinations ×
    /// 160 `KeyCode` representatives (all 128 ASCII scalars + non-ASCII +
    /// every non-`Char` variant) × 2 `chord` states. Asserts totality,
    /// release/system-chord dropping, and Caps Lock chord invariance (#433).
    #[test]
    fn bounded_key_lowering_is_total_and_caps_lock_invariant_on_chords() {
        check_key_lowering_caps_lock_chord_invariant(editor_key)
            .expect("editor_key must satisfy bounded totality and Caps Lock chord invariance");
    }

    /// Planted-fault negative (#1029): reintroducing the #433 bug (folding
    /// Caps Lock onto `KeyCode::Char` before chord matching) must be caught
    /// by `check_key_lowering_caps_lock_chord_invariant`.
    #[test]
    fn bounded_key_lowering_planted_fault_is_caught() {
        let buggy = |mut event: KeyEvent, chord: Option<char>| {
            if let (true, KeyCode::Char(c)) = (event.state.caps_lock, event.code) {
                if c.is_ascii_lowercase() {
                    event.code = KeyCode::Char(c.to_ascii_uppercase());
                }
            }
            editor_key(event, chord)
        };
        let err = check_key_lowering_caps_lock_chord_invariant(buggy)
            .expect_err("planted Caps Lock chord bug must be caught");
        assert!(
            err.contains("caps_lock altered chord"),
            "unexpected failure: {err}"
        );
    }
}
