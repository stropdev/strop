//! End-to-end AST text objects (`if`/`af`, `ic`/`ac`, `ia`/`aa`, `i/`/`a/`),
//! function motions (`]m`/`[m`/`]M`/`[M`), and Visual syntax-node expansion
//! (`an`/`in` and `Alt-o`/`Alt-i`) over live synchronous tree-sitter (#351).

use std::path::{Path, PathBuf};
use strop_core::frontend_input::{Input, Key, KeyCode, KeyEvent};
use strop_core::Buffer;
use strop_engine::editor::events::Request;
use strop_engine::editor::{Editor, Mode};

fn alt_key(ch: char) -> Request {
    let mut ev = KeyEvent::press(KeyCode::Char(ch));
    ev.modifiers.alt = true;
    Request::Input(Input::Key(ev))
}

fn rust_editor(src: &str) -> Editor {
    let mut buf = Buffer::from_text(src);
    buf.path = Some(Path::new("demo.rs").to_path_buf());
    Editor::new_in(buf, PathBuf::from("/tmp/strop-ast-test"))
}

#[test]
fn rust_ast_objects_preview_matches_execute_and_edits_cleanly() {
    let src = "\
// first line
// second line
struct Point {
    x: i32,
    y: i32,
}

fn add(a: i32, b: i32) -> i32 {
    a + b
}

fn sub(a: i32, b: i32) -> i32 {
    a - b
}
";
    // daa on first parameter absorbs trailing `, ` leaving clean syntax
    let mut ed = rust_editor(src);
    let a_pos = src.find("a: i32").unwrap();
    ed.set_head(a_pos);
    ed.feed_text("daa");
    assert!(
        ed.buf()
            .text()
            .to_string()
            .contains("fn add(b: i32) -> i32"),
        "daa should remove trailing comma + space: {}",
        ed.buf().text()
    );

    // daa on last parameter absorbs leading `, `
    let mut ed = rust_editor(src);
    let b_pos = src.find("b: i32").unwrap();
    ed.set_head(b_pos);
    ed.feed_text("daa");
    assert!(
        ed.buf()
            .text()
            .to_string()
            .contains("fn add(a: i32) -> i32"),
        "daa on last arg should remove leading comma: {}",
        ed.buf().text()
    );

    // dia keeps comma intact
    let mut ed = rust_editor(src);
    ed.set_head(a_pos);
    ed.feed_text("dia");
    assert!(
        ed.buf()
            .text()
            .to_string()
            .contains("fn add(, b: i32) -> i32"),
        "dia should keep separator: {}",
        ed.buf().text()
    );

    // dif deletes body inside braces, keeping `{` and `}`
    let mut ed = rust_editor(src);
    let body_pos = src.find("a + b").unwrap();
    ed.set_head(body_pos);
    ed.feed_text("dif");
    assert!(
        ed.buf()
            .text()
            .to_string()
            .contains("fn add(a: i32, b: i32) -> i32 {\n}"),
        "dif should leave empty braces: {}",
        ed.buf().text()
    );

    // daf deletes entire function
    let mut ed = rust_editor(src);
    ed.set_head(body_pos);
    ed.feed_text("daf");
    let text = ed.buf().text().to_string();
    assert!(!text.contains("fn add"), "daf should delete fn add");
    assert!(text.contains("fn sub"), "daf should preserve fn sub");

    // dac deletes entire struct
    let mut ed = rust_editor(src);
    let field_pos = src.find("x: i32").unwrap();
    ed.set_head(field_pos);
    ed.feed_text("dac");
    let text = ed.buf().text().to_string();
    assert!(!text.contains("struct Point"), "dac should delete struct");
    assert!(text.contains("fn add"), "dac should preserve functions");

    // da/ deletes the contiguous comment block
    let mut ed = rust_editor(src);
    ed.set_head(3);
    ed.feed_text("da/");
    let text = ed.buf().text().to_string();
    assert!(!text.contains("first line") && !text.contains("second line"));
    assert!(text.contains("struct Point"));
}

#[test]
fn function_motions_navigate_and_push_jumplist() {
    let src = "\
const X: i32 = 1;

fn one() {
    let a = 1;
}

fn two() {
    let b = 2;
}
";
    let mut ed = rust_editor(src);
    let one_start = src.find("fn one").unwrap();
    let two_start = src.find("fn two").unwrap();
    let one_end = src.find("let a = 1;\n}").unwrap() + "let a = 1;\n".len();

    ed.feed_text("]m");
    assert_eq!(ed.head(), one_start, "]m to fn one");
    ed.feed_text("]m");
    assert_eq!(ed.head(), two_start, "]m to fn two");
    ed.feed_text("[m");
    assert_eq!(ed.head(), one_start, "[m back to fn one");

    // Ctrl-O returns via jumplist
    ed.feed(Key::CtrlO);
    assert_eq!(ed.head(), two_start, "Ctrl-O restores prior function jump");

    // ]M jumps to end of function
    ed.set_head(0);
    ed.feed_text("]M");
    assert_eq!(ed.head(), one_end, "]M to end of fn one");
}

#[test]
fn visual_an_in_and_alt_o_i_grow_and_shrink_across_multiple_selections() {
    let src = "fn demo(x: i32) -> i32 { x + 1 }\n";
    let mut ed = rust_editor(src);
    let x_pos = src.find("x + 1").unwrap();
    ed.set_head(x_pos);
    ed.feed_text("v");
    assert_eq!(ed.mode(), Mode::Visual);

    // Visual `an` grows to `x + 1`, then `{ x + 1 }`, then the whole `fn demo...`
    ed.feed_text("an");
    let r1 = ed.visual_range().expect("r1");
    assert_eq!(ed.buf().slice_string(r1), "x + 1");

    ed.feed_text("an");
    let r2 = ed.visual_range().expect("r2");
    assert_eq!(ed.buf().slice_string(r2), "{ x + 1 }");

    // Alt-o through frontend input grows again without dropping Visual mode
    ed.handle_app_event(alt_key('o'));
    assert_eq!(ed.mode(), Mode::Visual);
    let r3 = ed.visual_range().expect("r3");
    assert_eq!(
        ed.buf().slice_string(r3),
        "fn demo(x: i32) -> i32 { x + 1 }"
    );

    // Alt-i unwinds one step back to `{ x + 1 }`
    ed.handle_app_event(alt_key('i'));
    assert_eq!(ed.mode(), Mode::Visual);
    assert_eq!(
        ed.buf().slice_string(ed.visual_range().unwrap()),
        "{ x + 1 }"
    );

    // `in` unwinds back to `x + 1`
    ed.feed_text("in");
    assert_eq!(ed.buf().slice_string(ed.visual_range().unwrap()), "x + 1");

    // Multi-cursor Visual `an` grows every selection independently
    let src2 = "fn a() { val + 1 }\nfn b() { val + 2 }\n";
    let mut ed2 = rust_editor(src2);
    let first_val = src2.find("val").unwrap();
    ed2.set_head(first_val);
    // gB selects every occurrence of `val` in Visual mode
    ed2.feed_text("gB");
    assert_eq!(ed2.mode(), Mode::Visual);
    assert_eq!(ed2.buf().slice_string(ed2.visual_range().unwrap()), "val");
    assert_eq!(
        ed2.extra_visual_ranges()
            .into_iter()
            .map(|r| ed2.buf().slice_string(r))
            .collect::<Vec<_>>(),
        vec!["val"]
    );
    // Step 1: grow -> `val + 1` and `val + 2`
    ed2.feed_text("an");
    assert_eq!(
        ed2.buf().slice_string(ed2.visual_range().unwrap()),
        "val + 1"
    );
    assert_eq!(
        ed2.extra_visual_ranges()
            .into_iter()
            .map(|r| ed2.buf().slice_string(r))
            .collect::<Vec<_>>(),
        vec!["val + 2"]
    );
    // Shrink pops both back together
    ed2.feed_text("in");
    assert_eq!(ed2.buf().slice_string(ed2.visual_range().unwrap()), "val");
    assert_eq!(
        ed2.extra_visual_ranges()
            .into_iter()
            .map(|r| ed2.buf().slice_string(r))
            .collect::<Vec<_>>(),
        vec!["val"]
    );
}

#[test]
fn plain_text_buffer_handles_ast_commands_gracefully() {
    let mut ed = Editor::new_in(
        Buffer::from_text("hello world\n"),
        PathBuf::from("/tmp/strop-ast-test"),
    );
    ed.feed_text("daf");
    assert_eq!(ed.buf().text().to_string(), "hello world\n");
    ed.feed_text("]m");
    assert_eq!(ed.head(), 0);
    ed.feed_text("van");
    assert_eq!(ed.mode(), Mode::Visual);
}
