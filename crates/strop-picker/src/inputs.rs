//! The picker's text fields and which of them has the keys.

use crate::{Field, LineEdit};

/// Both parked editors retain their text, caret and modal state.
pub struct Inputs {
    pub search: LineEdit,
    /// Replacement is a presentation/edit-intent facet, not another dataset.
    pub replace: LineEdit,
    pub replacement_visible: bool,
    pub focus: Field,
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            search: LineEdit::default(),
            replace: LineEdit::default(),
            replacement_visible: false,
            focus: Field::Search,
        }
    }
}

impl Inputs {
    /// The focused field's edit state — the engine's field machine
    /// drives normal-mode grammar through this handle.
    pub fn focused_mut(&mut self) -> &mut LineEdit {
        match self.focus {
            Field::Search => &mut self.search,
            Field::Replace => &mut self.replace,
        }
    }

    /// Bracketed paste into the focused field at its caret — one text
    /// payload, never keystrokes, and valid in either field mode (the
    /// ex line's pending reducer pastes the same way). Returns true
    /// when the search field changed, so the glue refreshes results.
    pub fn paste(&mut self, text: &str) -> bool {
        let search = self.focus == Field::Search;
        self.focused_mut().insert_str(text);
        search
    }

    /// Esc in a picker field enters normal mode (rootle's input boxes);
    /// Esc again closes — the editor calls `normal()` to decide.
    pub fn enter_normal(&mut self) {
        self.focused_mut().normal = true;
    }

    pub fn normal(&self) -> bool {
        match self.focus {
            Field::Search => &self.search,
            Field::Replace => &self.replace,
        }
        .normal
    }

    /// Field movement never moves either editor's parked caret.
    pub fn toggle_focus(&mut self) {
        self.focus = match self.focus {
            Field::Search => Field::Replace,
            Field::Replace => Field::Search,
        };
    }
}
