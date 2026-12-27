//! Release only the live document the user can see. In contrast with Enter,
//! Ctrl-X must never transfer to the future result of a pending ranking.
use super::{Editor, Kind, Payload, Picker, PickerGlue};
use crate::editor::{ex, feedback::Notice, Document};
use strop_core::Buffer;
use strop_paint::{EchoKind, KeyHint};

pub(super) fn report(editor: &mut Editor, kind: EchoKind, text: String) {
    editor.say(Notice {
        kind,
        text,
        hints: Vec::new(),
        right: None,
        second: None,
    });
}

pub(super) fn selected(editor: &mut Editor) {
    let Some(glue) = &editor.picker else { return };
    let picker = &glue.picker;
    if glue.rank_pending.is_some() || picker.error.is_some() || glue.query_diagnosed() {
        return;
    }
    let Some(item) = picker.current() else { return };
    let Payload::Buffer(id) = item.payload else {
        report(editor, EchoKind::Warning, "that file is not open".into());
        return;
    };
    let Some(doc) = editor.docs.get(id) else {
        report(
            editor,
            EchoKind::Warning,
            "buffer already closed — reopen the list".into(),
        );
        return;
    };
    let name = &item.text;
    let running = editor
        .terminal_phase(id)
        .is_some_and(strop_terminal::model::Phase::live);
    let dirty = doc.buf().is_dirty() && !editor.collections.contains_key(&id);
    if running || dirty {
        let reason = if running {
            "is running"
        } else {
            "has unsaved changes"
        };
        let action = if running || doc.buf().readonly {
            "open it"
        } else if doc.directory_metadata_ref().is_some() {
            "open it, then :w to review"
        } else if doc.file_target(&editor.cwd).is_none() {
            "open it, then :w NAME"
        } else {
            "open it, then :w"
        };
        editor.say(Notice {
            kind: EchoKind::Warning,
            text: format!("{name} {reason}, so it stays open"),
            hints: vec![KeyHint {
                keys: "enter",
                label: action.into(),
                short: None,
                rank: 0,
            }],
            right: None,
            second: None,
        });
        return;
    }
    // :bd of the final clean document normally exits. Here the list is a
    // continuing interaction, so give the window a buffer to return to.
    if editor.docs.len() == 1 {
        if editor.filesystem.unconfirmed() > 0 {
            report(
                editor,
                EchoKind::Warning,
                format!("{name} stays open — file changes are still unconfirmed"),
            );
            return;
        }
        if editor
            .docs
            .try_insert(Document::scratch(Buffer::from_text("")))
            .is_err()
        {
            report(
                editor,
                EchoKind::Failed,
                "document identity space exhausted".into(),
            );
            return;
        }
    }
    let name = name.clone();
    let index = picker.selected;
    let kind = picker.kind;
    let root = glue.file_root.clone();
    ex::delete_selected(editor, id, false);
    if editor.docs.get(id).is_some() || editor.should_quit {
        return;
    }
    let Some(glue) = editor.picker.as_mut() else {
        return;
    };
    let mut fresh = Picker::new(kind, Vec::new(), false);
    fresh.input = std::mem::take(&mut glue.picker.input);
    if kind == Kind::Buffers {
        editor.populate_open(&mut fresh, &editor.current_workspace_root());
    }
    let mut next = PickerGlue::diagnostics(fresh);
    next.file_root = root;
    editor.set_picker(next);
    editor.picker_input_changed();
    if let Some(glue) = &mut editor.picker {
        glue.picker.set_close_index(Some(index));
        report(editor, EchoKind::Message, format!("closed {name}"));
    }
}
