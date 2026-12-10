//! The facts the frame boundary decides from: what owns the keys, where the
//! panes are, and how the caret is drawn.

use strop_core::theme::ThemeId;

use super::super::prepare::{CellRect, ViewGeometry};
use super::super::{Editor, InputOwner, Mode};

/// What `render` branches on before it paints any surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Focus {
    /// The geometry the view was prepared for.
    pub geometry: ViewGeometry,
    pub theme: ThemeId,
    /// A terminal owns every pane row.
    pub terminal_input: bool,
    /// The kind of picker that owns the frame, if one is open.
    pub picker: Option<strop_picker::Kind>,
    pub layout: PaneLayout,
}

/// Where the prepared panes and their dividers are, in cells.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PaneLayout {
    pub active: usize,
    pub panes: Vec<CellRect>,
    pub dividers: Vec<CellRect>,
}

impl PaneLayout {
    /// The active pane's rect, if there is one.
    pub fn active_rect(&self) -> Option<CellRect> {
        self.panes.get(self.active).copied()
    }
}

/// Whether the host should treat the focused surface as text entry (an IME
/// or soft keyboard shows): the command line, a terminal, a picker's query
/// in insert, or an insert-mode document.
pub fn text_input(editor: &Editor) -> bool {
    match editor.input_owner() {
        InputOwner::Cmdline | InputOwner::Terminal => true,
        InputOwner::Picker => !editor.input_normal(),
        InputOwner::Document => editor.mode() == Mode::Insert,
        InputOwner::SubstituteConfirm
        | InputOwner::HoverCard
        | InputOwner::BlameCard
        | InputOwner::RecoveryOffer
        | InputOwner::UndoBrowser => false,
    }
}

pub(super) fn focus(editor: &Editor) -> Focus {
    let prepared = editor.prepared_view();
    Focus {
        geometry: editor.view_epoch().geometry,
        theme: editor.theme(),
        terminal_input: editor.terminal_input_active(),
        picker: editor.picker().map(|glue| glue.picker.kind),
        layout: PaneLayout {
            active: prepared.active_pane,
            panes: prepared.panes.iter().map(|window| window.rect).collect(),
            dividers: prepared.dividers.clone(),
        },
    }
}
