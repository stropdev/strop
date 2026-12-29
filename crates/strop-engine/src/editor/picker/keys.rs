//! Picker key and paste dispatch while a picker is open: every key
//! resolves against the live field state (insert, or the normal-mode
//! field machine), never against the document behind the card.

use super::{modes::Toggle, Editor, Kind, OpenDestination};
use strop_core::frontend_input::{Key, KeyCode, KeyEvent};

fn split_chord(letter: char) -> Option<OpenDestination> {
    match letter {
        'v' => Some(OpenDestination::Right),
        's' => Some(OpenDestination::Below),
        _ => None,
    }
}

impl Editor {
    /// The letter of an Alt chord the open picker binds (0093 §3.7): only
    /// such a chord arrives whole; any other Alt key keeps its terminal
    /// meaning of Escape-then-letter.
    pub(crate) fn picker_alt_chord(&self, key: &KeyEvent) -> Option<char> {
        let kind = self.picker.active.as_ref()?.picker.kind;
        match key.code {
            KeyCode::Char(letter) if key.modifiers.alt && !key.modifiers.control => {
                // Consume split chords, Alt-N normal-mode query entry (#1190),
                // and search mode toggles even on a non-place row.
                (letter == 'n'
                    || split_chord(letter).is_some()
                    || Toggle::bound(kind, letter).is_some())
                .then_some(letter)
            }
            _ => None,
        }
    }

    /// Flip one search toggle for the session and re-ask the source: the
    /// toggle changes what is searched, so the results are new results.
    fn toggle_search_mode(&mut self, letter: char) {
        let Some(toggle) = self
            .picker
            .active
            .as_ref()
            .and_then(|glue| Toggle::bound(glue.picker.kind, letter))
        else {
            return;
        };
        toggle.flip(&mut self.picker.ranking.modes);
        self.filesystem_picker_changed();
    }

    pub(crate) fn feed_picker(&mut self, key: Key) {
        let Some(glue) = &mut self.picker.active else {
            return;
        };
        if let Key::Alt(letter) = key {
            if let Some(destination) = split_chord(letter) {
                self.accept_current_picker(destination);
                return;
            }
        }
        if !matches!(key, Key::Enter | Key::CtrlO) {
            glue.deferred = None;
        }
        let search = glue.picker.kind == Kind::Search;
        let replace = search && glue.picker.replacement_visible;
        // the suggestion list owns accept/cancel while open (0051 R02)
        if glue.suggestions.is_some() {
            match key {
                Key::Up => {
                    let list = glue.suggestions.as_mut().unwrap();
                    list.selected = list.selected.saturating_sub(1);
                    return;
                }
                Key::Down | Key::Tab => {
                    let list = glue.suggestions.as_mut().unwrap();
                    list.selected = (list.selected + 1).min(list.items.len().saturating_sub(1));
                    return;
                }
                Key::Enter => {
                    self.accept_suggestion();
                    return;
                }
                Key::Esc => {
                    glue.suggestions = None;
                    return;
                }
                _ => {
                    glue.suggestions = None;
                }
            }
        }
        match key {
            Key::CtrlSpace => {
                self.open_suggestions();
            }
            // V2-02 (#1190): Alt-N enters modal normal-mode query editing,
            // while single Esc closes the picker immediately.
            Key::Alt('n') if !glue.picker.input_normal() => {
                glue.field_keys.clear();
                glue.picker.enter_normal();
            }
            Key::CtrlC | Key::Esc => {
                glue.field_keys.clear();
                let origin = glue.search.as_ref().map(|context| context.origin.clone());
                self.close_picker();
                if let Some(origin) =
                    origin.filter(|origin| self.world.docs.get(origin.document).is_some())
                {
                    self.jump_to(origin);
                }
            }
            Key::Enter => self.accept_current_picker(OpenDestination::Current),
            Key::Tab | Key::Backtab if matches!(glue.picker.kind, Kind::Files | Kind::Buffers) => {
                self.toggle_files_buffers_scope();
            }
            Key::Tab | Key::Backtab if replace => {
                if glue.search.as_ref().is_some_and(|context| {
                    context.scope.root.filesystem != strop_core::workspace::Filesystem::Local
                }) {
                    self.world.message =
                        "SSH Search is read-only; With and Review are unavailable".into();
                } else {
                    glue.field_keys.clear();
                    glue.picker.toggle_field();
                }
            }
            // ctrl-o: the included hits become a collection (0097).
            Key::CtrlO => self.open_collection_from_picker(),
            Key::CtrlD if search => {
                if glue.picker.toggle_file_excluded() {
                    self.search_intent_changed();
                } else {
                    self.world.message = "no source match selected".into();
                }
            }
            Key::CtrlX if search => {
                if glue.picker.toggle_excluded() {
                    self.search_intent_changed();
                } else {
                    self.world.message = "no source match selected".into();
                }
            }
            Key::CtrlX if matches!(glue.picker.kind, Kind::Files | Kind::Buffers) => {
                super::close::selected(self);
            }
            Key::CtrlD | Key::CtrlX | Key::CtrlZ => {}
            Key::Backspace => {
                if glue.picker.input_normal() {
                    // vim: BS in normal mode is h — a pure motion, so
                    // it never notifies the ranking seams
                    let _ = glue
                        .field_keys
                        .feed(glue.picker.active_field(), Key::Char('h'));
                } else if replace && glue.picker.field == strop_picker::Field::Replace {
                    glue.picker.pop_replace_char();
                    self.search_intent_changed();
                } else {
                    glue.picker.pop_char();
                    self.picker_input_changed();
                }
            }
            Key::CtrlL => self.world.needs_repaint = true,
            Key::CtrlT if search => self.toggle_search_replacement(),
            Key::Alt(letter) => self.toggle_search_mode(letter),
            // readline's unix-line-discard: in a query field the field's
            // key wins over the pager's (0091 B12)
            Key::CtrlU => {
                let replace_field = replace && glue.picker.field == strop_picker::Field::Replace;
                let field = glue.picker.active_field();
                let caret = field.cursor();
                if caret > 0 {
                    field.delete_range(0, caret);
                    if replace_field {
                        self.search_intent_changed();
                    } else {
                        self.picker_input_changed();
                    }
                }
            }
            Key::CtrlW | Key::CtrlT | Key::CtrlA => {}
            Key::CtrlF | Key::CtrlB | Key::CtrlV | Key::CtrlCaret | Key::CtrlQ | Key::CtrlS => {}
            Key::PageUp | Key::PageDown => {}
            Key::CtrlY | Key::CtrlE => {}
            Key::Up | Key::CtrlP => glue.picker.move_by(-1),
            Key::Down | Key::CtrlN => glue.picker.move_by(1),
            Key::Tab => glue.picker.move_by(1),
            Key::Backtab => glue.picker.move_by(-1),
            Key::Left => glue.picker.caret_left(),
            Key::Right => glue.picker.caret_right(),
            Key::Home => glue.picker.active_field().set_cursor(0),
            Key::End => glue.picker.active_field().set_cursor(usize::MAX),
            Key::Delete => {
                let replace_field = replace && glue.picker.field == strop_picker::Field::Replace;
                let field = glue.picker.active_field();
                let caret = field.cursor();
                let Some(next) = field.text()[caret..].chars().next() else {
                    return;
                };
                field.delete_range(caret, caret + next.len_utf8());
                if replace_field {
                    self.search_intent_changed();
                } else {
                    self.picker_input_changed();
                }
            }
            // bare j/k walk the result list (a picker, not a buffer);
            // mid-composition they are grammar (dj, 3j as motions)
            Key::Char('j') if glue.picker.input_normal() && glue.field_keys.is_ground() => {
                glue.picker.move_by(1)
            }
            Key::Char('k') if glue.picker.input_normal() && glue.field_keys.is_ground() => {
                glue.picker.move_by(-1)
            }
            Key::Char(_) | Key::CtrlR => {
                if glue.picker.input_normal() || (key == Key::CtrlR || glue.field_keys.register) {
                    // the field speaks the real vim grammar (0003 §2);
                    // a completed edit notifies exactly once — the
                    // revision diff replaces the old x/X whitelist, so
                    // dw ranks like x and pure motions never rerank
                    let replace_field =
                        replace && glue.picker.field == strop_picker::Field::Replace;
                    let before = glue.picker.active_field().revision();
                    let reply = glue.field_keys.feed(glue.picker.active_field(), key);
                    let write = glue.field_keys.take_write();
                    if let Some(write) = write {
                        self.store_field_write(write);
                    }
                    let Some(glue) = self.picker.active.as_mut() else {
                        return;
                    };
                    match reply {
                        super::super::field::FieldReply::Consumed => {
                            if glue.picker.active_field().revision() != before {
                                if replace_field {
                                    self.search_intent_changed();
                                } else {
                                    self.picker_input_changed();
                                }
                            }
                        }
                        super::super::field::FieldReply::ReadRegister(name) => {
                            self.paste_from(
                                name,
                                crate::editor::registers::PasteDestination::Picker,
                            );
                        }
                        super::super::field::FieldReply::Refused(message) => {
                            self.world.message = message
                        }
                    }
                } else if let Key::Char(c) = key {
                    if replace && glue.picker.field == strop_picker::Field::Replace {
                        glue.picker.push_replace_char(c);
                        self.search_intent_changed();
                    } else {
                        glue.picker.push_char(c);
                        self.picker_input_changed();
                    }
                }
            }
        }
    }

    /// Bracketed paste while a picker is open edits the focused field
    /// (query, replacement or remote address); it never reaches the
    /// document behind the card. Multi-line payloads are rejected with
    /// a message — a dropped keystroke with no feedback reads as a
    /// broken terminal, not as an editor decision.
    pub(crate) fn paste_picker(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let Some(glue) = &mut self.picker.active else {
            return;
        };
        if text.contains(['\r', '\n']) {
            self.world.message = "picker input cannot contain a newline".into();
            return;
        }
        if glue.picker.paste(text) {
            self.picker_input_changed();
        } else {
            self.search_intent_changed();
        }
    }
}
