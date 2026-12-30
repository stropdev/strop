//! Picker key and paste dispatch while a picker is open: every key
//! resolves against the live field state (insert, or the normal-mode
//! field machine), never against the document behind the card.

use super::super::field::FieldReply;
use super::{modes::Toggle, Editor, Kind, OpenDestination, PickerGlue};
use crate::editor::registers::PasteDestination;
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
        if suggestion_key(self, key) {
            return;
        }
        let Some(glue) = &mut self.picker.active else {
            return;
        };
        let search = glue.picker.kind == Kind::Search;
        let replace = search && glue.picker.inputs.replacement_visible;
        match key {
            Key::CtrlSpace => {
                self.open_suggestions();
            }
            // V2-02 (#1190): Alt-N enters modal normal-mode query editing,
            // while single Esc closes the picker immediately.
            Key::Alt('n') if !glue.picker.inputs.normal() => {
                glue.field_keys.clear();
                glue.picker.inputs.enter_normal();
            }
            Key::CtrlC | Key::Esc => dismiss(self),
            Key::Enter => self.accept_current_picker(OpenDestination::Current),
            Key::Tab | Key::Backtab if matches!(glue.picker.kind, Kind::Files | Kind::Buffers) => {
                self.toggle_files_buffers_scope();
            }
            Key::Tab | Key::Backtab if replace => switch_replace_field(self),
            // ctrl-o: the included hits become a collection (0097).
            Key::CtrlO => self.open_collection_from_picker(),
            Key::CtrlD if search => {
                let toggled = glue.picker.toggle_file_excluded();
                exclusion_toggled(self, toggled);
            }
            Key::CtrlX if search => {
                let toggled = glue.picker.toggle_excluded();
                exclusion_toggled(self, toggled);
            }
            Key::CtrlX if matches!(glue.picker.kind, Kind::Files | Kind::Buffers) => {
                super::close::selected(self);
            }
            Key::CtrlD | Key::CtrlX | Key::CtrlZ => {}
            Key::Backspace => erase_before_caret(self, replace),
            Key::CtrlL => self.world.needs_repaint = true,
            Key::CtrlT if search => self.toggle_search_replacement(),
            Key::Alt(letter) => self.toggle_search_mode(letter),
            // readline's unix-line-discard: in a query field the field's
            // key wins over the pager's (0091 B12)
            Key::CtrlU => erase_to_start(self, replace),
            Key::CtrlW | Key::CtrlT | Key::CtrlA => {}
            Key::CtrlF | Key::CtrlB | Key::CtrlV | Key::CtrlCaret | Key::CtrlQ | Key::CtrlS => {}
            Key::PageUp | Key::PageDown => {}
            Key::CtrlY | Key::CtrlE => {}
            Key::Up | Key::CtrlP => glue.picker.move_by(-1),
            Key::Down | Key::CtrlN => glue.picker.move_by(1),
            Key::Tab => glue.picker.move_by(1),
            Key::Backtab => glue.picker.move_by(-1),
            Key::Left => glue.picker.inputs.focused_mut().move_left(),
            Key::Right => glue.picker.inputs.focused_mut().move_right(),
            Key::Home => glue.picker.inputs.focused_mut().set_cursor(0),
            Key::End => glue.picker.inputs.focused_mut().set_cursor(usize::MAX),
            Key::Delete => erase_at_caret(self, replace),
            // bare j/k walk the result list (a picker, not a buffer);
            // mid-composition they are grammar (dj, 3j as motions)
            Key::Char('j') if glue.picker.inputs.normal() && glue.field_keys.is_ground() => {
                glue.picker.move_by(1)
            }
            Key::Char('k') if glue.picker.inputs.normal() && glue.field_keys.is_ground() => {
                glue.picker.move_by(-1)
            }
            Key::Char(_) | Key::CtrlR => {
                if glue.picker.inputs.normal() || (key == Key::CtrlR || glue.field_keys.register) {
                    field_grammar_key(self, key, replace);
                } else if let Key::Char(c) = key {
                    type_char(self, c, replace);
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
        if glue.picker.inputs.paste(text) {
            self.picker_input_changed();
        } else {
            self.search_intent_changed();
        }
    }
}

/// The suggestion list owns accept/cancel while open (0051 R02). True when
/// it took the key; any other key dismisses it and acts as usual.
fn suggestion_key(editor: &mut Editor, key: Key) -> bool {
    let Some(glue) = editor.picker.active.as_mut() else {
        return false;
    };
    let Some(list) = glue.suggestions.as_mut() else {
        return false;
    };
    match key {
        Key::Up => list.selected = list.selected.saturating_sub(1),
        Key::Down | Key::Tab => {
            list.selected = (list.selected + 1).min(list.items.len().saturating_sub(1));
        }
        Key::Enter => editor.accept_suggestion(),
        Key::Esc => glue.suggestions = None,
        _ => {
            glue.suggestions = None;
            return false;
        }
    }
    true
}

/// Close the picker; a search returns to where it started.
fn dismiss(editor: &mut Editor) {
    let Some(glue) = editor.picker.active.as_mut() else {
        return;
    };
    glue.field_keys.clear();
    let origin = glue.search.as_ref().map(|context| context.origin.clone());
    editor.close_picker();
    if let Some(origin) = origin.filter(|origin| editor.world.docs.get(origin.document).is_some()) {
        editor.jump_to(origin);
    }
}

fn switch_replace_field(editor: &mut Editor) {
    let Some(glue) = editor.picker.active.as_mut() else {
        return;
    };
    if glue.search.as_ref().is_some_and(|context| {
        context.scope.root.filesystem != strop_core::workspace::Filesystem::Local
    }) {
        editor.world.message = "SSH Search is read-only; With and Review are unavailable".into();
    } else {
        glue.field_keys.clear();
        glue.picker.inputs.toggle_focus();
    }
}

fn exclusion_toggled(editor: &mut Editor, toggled: bool) {
    if toggled {
        editor.search_intent_changed();
    } else {
        editor.world.message = "no source match selected".into();
    }
}

fn in_replace_field(glue: &PickerGlue, replace: bool) -> bool {
    replace && glue.picker.inputs.focus == strop_picker::Field::Replace
}

/// A replacement edit changes the search intent; a query edit re-asks.
fn field_edited(editor: &mut Editor, replace_field: bool) {
    if replace_field {
        editor.search_intent_changed();
    } else {
        editor.picker_input_changed();
    }
}

fn erase_before_caret(editor: &mut Editor, replace: bool) {
    let Some(glue) = editor.picker.active.as_mut() else {
        return;
    };
    if glue.picker.inputs.normal() {
        // vim: BS in normal mode is h — a pure motion, so it never
        // notifies the ranking seams
        let _ = glue
            .field_keys
            .feed(glue.picker.inputs.focused_mut(), Key::Char('h'));
        return;
    }
    let replace_field = in_replace_field(glue, replace);
    if replace_field {
        glue.picker.inputs.replace.backspace();
    } else {
        glue.picker.inputs.search.backspace();
    }
    field_edited(editor, replace_field);
}

fn erase_to_start(editor: &mut Editor, replace: bool) {
    let Some(glue) = editor.picker.active.as_mut() else {
        return;
    };
    let replace_field = in_replace_field(glue, replace);
    let field = glue.picker.inputs.focused_mut();
    let caret = field.cursor();
    if caret > 0 {
        field.delete_range(0, caret);
        field_edited(editor, replace_field);
    }
}

fn erase_at_caret(editor: &mut Editor, replace: bool) {
    let Some(glue) = editor.picker.active.as_mut() else {
        return;
    };
    let replace_field = in_replace_field(glue, replace);
    let field = glue.picker.inputs.focused_mut();
    let caret = field.cursor();
    let Some(next) = field.text()[caret..].chars().next() else {
        return;
    };
    field.delete_range(caret, caret + next.len_utf8());
    field_edited(editor, replace_field);
}

/// The field speaks the real vim grammar (0003 §2); a completed edit
/// notifies exactly once — the revision diff replaces the old x/X
/// whitelist, so dw ranks like x and pure motions never rerank.
fn field_grammar_key(editor: &mut Editor, key: Key, replace: bool) {
    let Some(glue) = editor.picker.active.as_mut() else {
        return;
    };
    let replace_field = in_replace_field(glue, replace);
    let before = glue.picker.inputs.focused_mut().revision();
    let reply = glue.field_keys.feed(glue.picker.inputs.focused_mut(), key);
    if let Some(write) = glue.field_keys.take_write() {
        editor.store_field_write(write);
    }
    let Some(glue) = editor.picker.active.as_mut() else {
        return;
    };
    match reply {
        FieldReply::Consumed => {
            if glue.picker.inputs.focused_mut().revision() != before {
                field_edited(editor, replace_field);
            }
        }
        FieldReply::ReadRegister(name) => {
            editor.paste_from(name, PasteDestination::Picker);
        }
        FieldReply::Refused(message) => editor.world.message = message,
    }
}

fn type_char(editor: &mut Editor, c: char, replace: bool) {
    let Some(glue) = editor.picker.active.as_mut() else {
        return;
    };
    let replace_field = in_replace_field(glue, replace);
    if replace_field {
        glue.picker.inputs.replace.insert_char(c);
    } else {
        glue.picker.inputs.search.insert_char(c);
    }
    field_edited(editor, replace_field);
}
