//! `:g` on large buffers and `Ctrl-C` (plan 0108 H4). Its line-by-line
//! semantics diff against Neovim in the differential corpus.

use super::{editor, text};
use strop_core::frontend_input::{Input, KeyEvent, Modifiers};

fn ctrl_c() -> Input {
    Input::Key(KeyEvent {
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
        ..KeyEvent::press(strop_core::frontend_input::KeyCode::Char('c'))
    })
}

/// A `Ctrl-C` the key reader saw while `:g` runs stops it before the
/// next line; what it did stays one undo step. Taking that `Ctrl-C` as
/// input afterwards lowers the flag.
#[test]
fn ctrl_c_stops_global_and_normal_between_lines() {
    let mut e = editor("a\na\na\n");
    e.interrupt().raise();
    e.feed_text(":g/a/d\r");
    assert_eq!(text(&e), "a\na\na\n");
    assert_eq!(e.world.message, "Interrupted");
    e.feed_text(":%norm Ax\r");
    assert_eq!(
        text(&e),
        "a\na\na\n",
        "still pending: the key has not arrived"
    );
    e.handle_frontend_input(ctrl_c());
    e.feed_text(":g/a/s/a/b/\r");
    assert_eq!(text(&e), "b\nb\nb\n");
    e.feed_text("u");
    assert_eq!(text(&e), "a\na\na\n");
}
