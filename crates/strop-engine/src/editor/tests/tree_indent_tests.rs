//! Structural indent on the document's one syntax tree (#309).
use super::smartindent_tests::code_editor;

/// 400 functions: past every lexical shortcut, nested three deep.
fn source() -> String {
    let mut text = String::new();
    for index in 0..400 {
        text.push_str(&format!(
            "fn f{index}(x: u32) -> u32 {{\n    if x > {index} {{\n        call(x,\n            {index})\n    }} else {{\n        x\n    }}\n}}\n\n"
        ));
    }
    text
}

#[test]
fn a_published_tree_answers_o_and_enter_on_the_input_path() {
    let text = source();
    let mut editor = code_editor(&text, "big.rs");
    editor.analysis_fixture().unwrap();
    let admitted = editor.admission_probe().resolutions;
    let line = text.find("fn f300(").unwrap() + "fn f300(x: u32) -> u32 {\n    if x > 300 {".len();
    editor.set_head(line - 1);
    editor.feed_text("o");
    assert!(
        !editor.analysis.resolution.blocked(),
        "the tree answered without a job"
    );
    editor.feed_text("y<esc>");
    let opened = editor.buf().text().to_string();
    assert!(opened.contains("    if x > 300 {\n        y\n        call(x,"));
    // inside the open call: Enter lands one unit in, the closer aligns
    editor.analysis_fixture().unwrap();
    let at = opened.find("call(x,\n            300)").unwrap() + "call(".len();
    editor.set_head(at);
    editor.feed_text("i<cr><esc>");
    assert!(!editor.analysis.resolution.blocked());
    assert!(editor
        .buf()
        .text()
        .to_string()
        .contains("        call(\n            x,\n            300)"));
    assert_eq!(editor.admission_probe().resolutions, admitted);
}

#[test]
fn a_tree_behind_the_buffer_defers_and_keeps_typeahead_in_order() {
    // Under #1181, `< 2 MiB` buffers keep their syntax tree updated synchronously
    // inside `transact::settle`, so `o` immediately after an edit never blocks on
    // a background resolution job.
    let text = source();
    let mut editor = code_editor(&text, "big.rs");
    let line = text.find("fn f200(").unwrap() + "fn f200(x: u32) -> u32 {".len();
    editor.set_head(line);
    editor.feed_text("a <esc>");
    let admitted = editor.admission_probe().resolutions;
    editor.feed_text("oxyz<esc>");
    assert!(!editor.analysis.resolution.blocked());
    assert_eq!(editor.admission_probe().resolutions, admitted);
    assert!(editor
        .buf()
        .text()
        .to_string()
        .contains("fn f200(x: u32) -> u32 { \n    xyz\n    if x > 200 {"));
}

#[test]
fn a_file_too_large_to_parse_indents_from_the_previous_line_and_says_so_once() {
    let unit = "fn f() {\n    if x {\n        y(\n";
    let text = unit.repeat(strop_syntax::PARSE_LIMIT / unit.len() + 1);
    let mut editor = code_editor(&text, "huge.rs");
    editor.set_head(text.len() - 1);
    editor.feed_text("o");
    assert!(!editor.analysis.resolution.blocked(), "no parse starts");
    assert!(editor.world.message.contains("too large to parse"));
    editor.feed_text("z<esc>");
    assert!(editor
        .buf()
        .text()
        .to_string()
        .ends_with("        y(\n        z\n"));
    editor.world.message.clear();
    editor.feed_text("o<esc>");
    assert!(editor.world.message.is_empty(), "said once");
}

#[test]
fn edits_during_analysis_still_leave_the_next_frame_a_current_tree() {
    use crate::view::ViewGeometry;
    let geometry = ViewGeometry {
        columns: 120,
        rows: 40,
    };
    let text = source();
    let mut editor = code_editor(&text, "big.rs");
    editor.feed_text(":2005\r");
    editor.prepare_view(geometry);
    editor.wait_analysis();
    // two edits while the first one's analysis is in flight: it lands
    // superseded, and only the frame after it can ask again
    editor.feed_text("ox<esc>");
    editor.prepare_view(geometry);
    editor.feed_text("u");
    editor.prepare_view(geometry);
    editor.wait_analysis();
    editor.prepare_view(geometry);
    editor.wait_analysis();
    let admitted = editor.admission_probe().resolutions;
    editor.feed_text("o");
    assert!(!editor.analysis.resolution.blocked());
    assert_eq!(editor.admission_probe().resolutions, admitted);
}
