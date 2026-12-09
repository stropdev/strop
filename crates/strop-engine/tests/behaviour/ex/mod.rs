//! Lifted from editor/ex/tests.

mod buffers;
mod commands;
mod confirm;
mod directory;
mod global;
mod tabs;

use strop_core::Buffer;
use strop_engine::editor::{Editor, Mode};

fn editor(text: &str) -> Editor {
    Editor::new_in(Buffer::from_text(text), "/project".into())
}

fn text(editor: &Editor) -> String {
    editor.observation().text
}
