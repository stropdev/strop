//! Lifted from editor/cmdline/tests.

mod accept;
mod errors;
mod history;
mod keys;
mod window;

use strop_core::Buffer;
use strop_engine::editor::Editor;

fn editor(text: &str) -> Editor {
    Editor::new(Buffer::from_text(text))
}

/// The line after typing `keys` (strop key notation) on a fresh editor.
fn line_after(keys: &str) -> String {
    let mut e = editor("one two\n");
    e.feed_text(keys);
    e.observation().cmdline.to_owned()
}
