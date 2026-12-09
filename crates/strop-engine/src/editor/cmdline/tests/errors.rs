//! Errors that look like errors (plan 0110 step 6): a failed line says
//! so as a failure; a command that worked does not.

use super::editor;

#[test]
fn messages_keeps_the_failure_kind() {
    let mut e = editor("one\n");
    e.feed_text(":wrte<cr>");
    e.log_echo_message();
    e.feed_text(":messages<cr>");
    let text = e.buf().text().to_string();
    assert!(text.contains("✗ not an editor command: wrte"), "{text}");
}
