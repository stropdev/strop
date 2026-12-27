//! The facts the frame boundary decides from: what owns the keys, where the
//! panes are, and how the caret is drawn.

use super::super::{DocumentSource, Editor, InputOwner, Mode};
use strop_paint::{Focus, PaneLayout};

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
        | InputOwner::HunkCard
        | InputOwner::BlameCard
        | InputOwner::RecoveryOffer
        | InputOwner::UndoBrowser => false,
    }
}

pub(super) fn focus(editor: &Editor) -> Focus {
    let prepared = editor.prepared_view();
    Focus {
        source_position: !editor.panes().is_empty()
            && !super::cmdline::is_open(editor)
            && !editor.picker_open()
            && matches!(
                editor.cur().source,
                DocumentSource::File | DocumentSource::Scratch | DocumentSource::Remote(_)
            ),
        geometry: editor.view_epoch().geometry,
        theme: editor.theme(),
        terminal_input: editor.terminal_input_active(),
        text_input: text_input(editor),
        active: prepared
            .pane(prepared.active_pane)
            .map(|pane| strop_paint::ActivePane {
                pane: pane.id,
                document: (u64::from(pane.doc.generation()) << 32)
                    | u64::try_from(pane.doc.index()).unwrap_or(u64::MAX),
                revision: pane.revision.get(),
            }),
        picker: editor.picker().map(|glue| glue.picker.kind),
        layout: PaneLayout {
            active: prepared.active_pane,
            panes: prepared.panes.iter().map(|window| window.rect).collect(),
            dividers: prepared.dividers.clone(),
        },
    }
}
