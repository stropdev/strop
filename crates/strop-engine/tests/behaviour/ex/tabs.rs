//! Lifted from editor/ex/tests/tabs.rs.

use super::*;

#[test]
fn tab_completion_lists_the_tab_commands() {
    let mut e = editor("x\n");
    e.feed_text(":tab");
    let menu = e.cmdline_menu().expect("the menu opens as you type");
    let names: Vec<_> = menu.rows().iter().map(|row| row.text()).collect();
    for name in ["tab", "tabnext", "tabnew", "tabclose", "tabmove"] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
}
