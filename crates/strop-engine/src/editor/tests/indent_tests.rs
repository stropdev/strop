use super::*;

#[test]
fn enter_copies_and_deepens_indent() {
    let mut e = Editor::new(Buffer::from_text("fn f() {\n    let x = 1;\n}\n"));
    e.feed_text("j$"); // on the let line, at EOL
    e.feed(strop_core::frontend_input::Key::Char('a'));
    e.feed(strop_core::frontend_input::Key::Enter);
    e.feed_text("let y = 2;");
    assert_eq!(
        e.buf().text().to_string(),
        "fn f() {\n    let x = 1;\n    let y = 2;\n}\n"
    );
    // after an opener, one level deeper
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("gg$");
    e.feed(strop_core::frontend_input::Key::Char('a'));
    e.feed(strop_core::frontend_input::Key::Enter);
    e.feed_text("// body");
    let got = e.buf().text().to_string();
    assert!(got.starts_with("fn f() {\n    // body"), "got: {got:?}");
}

#[test]
fn o_auto_indents() {
    let mut e = Editor::new(Buffer::from_text("fn f() {\n}\n"));
    e.feed_text("o");
    e.feed_text("let x = 1;");
    assert_eq!(e.buf().text().to_string(), "fn f() {\n    let x = 1;\n}\n");
}

#[test]
fn tab_size_from_config() {
    let mut e = Editor::new(Buffer::from_text("a\nb\n"));
    e.config = crate::config::Config {
        tab_size: 2,
        ..Default::default()
    };
    e.reresolve_indents();
    e.feed_text(">>");
    assert_eq!(e.buf().text().to_string(), "  a\nb\n");
    e.feed_text("<<");
    assert_eq!(e.buf().text().to_string(), "a\nb\n");
}

#[test]
fn new_file_opens_empty_and_saves() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("new.rs");
    let mut e = Editor::new(
        crate::editor::test_support::open_buffer(&path).expect("missing file is a new buffer"),
    );
    assert_eq!(e.buf().len_bytes(), 0);
    e.feed_text("ifresh");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text(":w<cr>");
    e.wait_io().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "fresh");
}

#[test]
fn tab_key_inserts_the_documents_indent_unit() {
    // spaces document: Tab inserts the width in spaces
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.feed_text("i");
    e.feed(strop_core::frontend_input::Key::Tab);
    assert_eq!(e.buf().text().to_string(), "    x\n");
    // tabs document (detected from content): Tab inserts one tab.
    // Detection needs real evidence (0051 R08): one line is a guess.
    let mut e = Editor::new(Buffer::from_text(
        "\t\ta = 1\n\t\tb = 2\n\t\tc = 3\n\t\tx = 1\n",
    ));
    e.reresolve_indents();
    assert_eq!(e.cur().indent.style, crate::config::IndentStyle::Tabs);
    e.feed_text("Gi");
    e.feed(strop_core::frontend_input::Key::Tab);
    assert_eq!(
        e.buf().text().to_string(),
        "\t\ta = 1\n\t\tb = 2\n\t\tc = 3\n\t\t\tx = 1\n"
    );
}

#[test]
fn detection_follows_the_files_own_convention() {
    // a two-space file: >> adds two, not the config default four.
    // (0051 R08: detection needs ≥4 evidence lines — three is a guess)
    let mut e = Editor::new(Buffer::from_text(
        "fn f() {\n  let x = 1;\n  let y = 2;\n  let z = 3;\n  let w = 4;\n}\n",
    ));
    e.reresolve_indents();
    assert_eq!(e.cur().indent.width, 2);
    e.feed_text(">>");
    assert_eq!(e.buf().line_text(0), "  fn f() {");
}

#[test]
fn detection_off_uses_config_despite_content() {
    let mut e = Editor::new(Buffer::from_text(
        "fn f() {\n  let x = 1;\n  let y = 2;\n  let z = 3;\n  let w = 4;\n}\n",
    ));
    e.config = crate::config::Config {
        indent_detect: false,
        ..Default::default()
    };
    e.reresolve_indents();
    assert_eq!(e.cur().indent.width, 4, "config wins when detection is off");
}

#[test]
fn tabs_style_config_indents_with_tabs() {
    let mut e = Editor::new(Buffer::from_text("a\nb\n"));
    e.config = crate::config::Config {
        indent_style: crate::config::IndentStyle::Tabs,
        ..Default::default()
    };
    e.reresolve_indents();
    e.feed_text(">>");
    assert_eq!(e.buf().line_text(0), "\ta");
    e.feed_text("<<");
    assert_eq!(e.buf().line_text(0), "a");
}

/// 0051 R08: a tab-indented file keeps the configured display width —
/// detection of the Tab style is not a license to hardcode 4.
#[test]
fn detected_tabs_keep_the_configured_width() {
    let mut e = Editor::new(Buffer::from_text("\ta;\n\tb;\n\t\tc;\n\td;\n"));
    e.config = crate::config::Config {
        tab_size: 8,
        ..Default::default()
    };
    e.reresolve_indents();
    assert_eq!(e.cur().indent.style, crate::config::IndentStyle::Tabs);
    assert_eq!(
        e.cur().indent.width,
        8,
        "width comes from config, not detection"
    );
    assert_eq!(
        e.cur().indent.width_source,
        crate::editor::document::IndentSource::Configured
    );
}

/// 0051 R08: `:tab-size N` beats detection and config — for rendering
/// and new indentation, never for existing bytes.
#[test]
fn tab_size_override_beats_detection() {
    let mut e = Editor::new(Buffer::from_text(
        "fn f() {\n  let x = 1;\n  let y = 2;\n  let z = 3;\n  let w = 4;\n}\n",
    ));
    e.reresolve_indents();
    assert_eq!(e.cur().indent.width, 2);
    e.tab_size_command("8");
    let indent = e.cur().indent;
    assert_eq!(indent.width, 8);
    assert_eq!(
        indent.width_source,
        crate::editor::document::IndentSource::Manual
    );
    // the detected style survives; only the width was overridden
    assert_eq!(indent.style, crate::config::IndentStyle::Spaces);
    assert_eq!(
        indent.style_source,
        crate::editor::document::IndentSource::Detected
    );
    assert!(
        e.message.contains("manual"),
        "feedback names the provenance: {}",
        e.message
    );
    e.feed_text(">>");
    assert_eq!(e.buf().line_text(0), "        fn f() {");
}

/// 0051 R08: `:tab-size auto` clears the width override; the
/// detection/config policy decides again.
#[test]
fn tab_size_auto_clears_the_override() {
    let mut e = Editor::new(Buffer::from_text(
        "fn f() {\n  let x = 1;\n  let y = 2;\n  let z = 3;\n  let w = 4;\n}\n",
    ));
    e.reresolve_indents();
    e.tab_size_command("8");
    assert_eq!(e.cur().indent.width, 8);
    e.tab_size_command("auto");
    let indent = e.cur().indent;
    assert_eq!(indent.width, 2, "detection decides again");
    assert_eq!(
        indent.width_source,
        crate::editor::document::IndentSource::Detected
    );
}

/// 0051 R08: widths outside 1–16 are refused visibly; nothing changes.
#[test]
fn tab_size_out_of_range_is_refused_visibly() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    for bad in ["0", "17", "4000", "banana", "4.5"] {
        e.tab_size_command(bad);
        assert!(
            e.message.contains("1–16"),
            "{bad:?}: refusal names the range: {}",
            e.message
        );
        assert_eq!(e.cur().indent.width, 4, "{bad:?}: nothing changed");
        assert_eq!(e.cur().indent_override.width, None);
    }
    // the bounds themselves are accepted
    e.tab_size_command("1");
    assert_eq!(e.cur().indent.width, 1);
    e.tab_size_command("16");
    assert_eq!(e.cur().indent.width, 16);
}

/// 0051 R08: `:indent-style` overrides the style side only; `auto`
/// clears it; anything else is refused visibly.
#[test]
fn indent_style_override_and_refusal() {
    let mut e = Editor::new(Buffer::from_text(
        "fn f() {\n  let x = 1;\n  let y = 2;\n  let z = 3;\n  let w = 4;\n}\n",
    ));
    e.reresolve_indents();
    e.indent_style_command("tabs");
    let indent = e.cur().indent;
    assert_eq!(indent.style, crate::config::IndentStyle::Tabs);
    assert_eq!(
        indent.style_source,
        crate::editor::document::IndentSource::Manual
    );
    // a manual tabs style cannot reuse the detected spaces width
    assert_eq!(indent.width, 4, "width falls back to configured");
    e.feed_text(">>");
    assert_eq!(e.buf().line_text(0), "\tfn f() {");
    e.feed_text("u");
    e.indent_style_command("auto");
    assert_eq!(e.cur().indent.style, crate::config::IndentStyle::Spaces);
    assert_eq!(e.cur().indent.width, 2, "detection decides again");
    e.indent_style_command("bogus");
    assert!(
        e.message.contains("spaces, tabs or auto"),
        "visible refusal: {}",
        e.message
    );
}

/// 0051 R08: overrides live on the document — config refreshes and
/// other buffers never change them.
#[test]
fn override_survives_refresh_and_other_buffers() {
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("other.txt");
    std::fs::write(
        &other,
        "eight:\n        eight\n        eight\n        eight\n",
    )
    .unwrap();
    let mut e = Editor::new(Buffer::from_text(
        "fn f() {\n  let x = 1;\n  let y = 2;\n  let z = 3;\n  let w = 4;\n}\n",
    ));
    e.reresolve_indents();
    e.tab_size_command("3");
    assert_eq!(e.cur().indent.width, 3);
    let first = e.current();
    // a config refresh (startup layering) preserves the override
    e.reresolve_indents();
    assert_eq!(e.cur().indent.width, 3, "refresh preserves the override");
    // opening another buffer never touches this document's override
    let second = e.open_fixture(&other).unwrap();
    assert_eq!(e.current(), second);
    assert_eq!(e.cur().indent.width, 8, "the other buffer resolves its own");
    e.switch_to(first);
    assert_eq!(e.cur().indent.width, 3, "the override is per buffer");
}

/// 0051 R08: the selector shows current setting + provenance, applies
/// rows, and validates a typed custom width on accept.
#[test]
fn tab_size_selector_applies_and_validates() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.tab_size_command("");
    let glue = e
        .picker
        .as_ref()
        .expect("bare :tab-size opens the selector");
    assert_eq!(glue.picker.kind, strop_picker::Kind::TabSize);
    let texts: Vec<&str> = glue.picker.items.iter().map(|i| i.text.as_str()).collect();
    assert!(
        glue.picker.items.iter().any(|i| {
            i.badge.as_deref() == Some("4") && i.text.contains("current (configured)")
        }),
        "the current setting and provenance are marked: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("style: spaces")),
        "style choices ride the same selector: {texts:?}"
    );
    // Acceptance goes through the selector that owns the captured source.
    e.feed_text("3");
    e.wait_picker();
    e.feed(strop_core::frontend_input::Key::Enter);
    assert_eq!(e.cur().indent.width, 3);
    assert_eq!(
        e.cur().indent.width_source,
        crate::editor::document::IndentSource::Manual
    );
    // a valid typed custom width applies; invalid ones refuse visibly
    e.accept_indent_choice(e.current(), strop_picker::IndentChoice::CustomWidth, "5");
    assert_eq!(e.cur().indent.width, 5);
    e.accept_indent_choice(e.current(), strop_picker::IndentChoice::CustomWidth, "99");
    assert!(e.message.contains("1–16"), "{}", e.message);
    assert_eq!(e.cur().indent.width, 5, "refusal changes nothing");
    e.accept_indent_choice(e.current(), strop_picker::IndentChoice::CustomWidth, "");
    assert!(e.message.contains("type a width"), "{}", e.message);
}

/// The ex surface: `:indent-style tabs` reaches the same override.
#[test]
fn indent_style_ex_command_sets_the_style() {
    let mut e = Editor::new(Buffer::from_text("fn f() {\n    x;\n}\n"));
    e.reresolve_indents();
    e.feed_text(":indent-style tabs\r");
    assert_eq!(e.cur().indent.style, crate::config::IndentStyle::Tabs);
    e.feed_text("j>>");
    // as Vim's set_indent: the whole indentation is rewritten in the style
    assert_eq!(e.buf().line_text(1), "\t\tx;");
    e.feed_text(":indent-style\r");
    let selector = e.picker.as_ref().expect("no argument opens the selector");
    assert_eq!(selector.picker.kind, strop_picker::Kind::TabSize);
}

/// Indent detection RFC: a reload replaces the text and detects again —
/// the verdict from before the reload does not survive it.
#[test]
fn a_reload_detects_the_indentation_again() {
    let mut e = Editor::new(Buffer::from_text("fn f() {\n  a;\n  b;\n}\n"));
    e.reresolve_indents();
    assert_eq!(e.cur().indent.width, 2);
    let id = e.current();
    let replacement =
        crate::editor::document::Document::new(Buffer::from_text("fn f() {\n\ta;\n\tb;\n}\n"));
    e.publish_source_snapshot(id, replacement).unwrap();
    assert_eq!(e.cur().indent.style, crate::config::IndentStyle::Tabs);
    assert_eq!(
        e.cur().indent.style_source,
        crate::editor::document::IndentSource::Detected
    );
}

/// Indent detection RFC: `:tab-size auto` reads the text as it is now,
/// not as it was at open.
#[test]
fn tab_size_auto_reads_the_text_as_it_is_now() {
    let mut e = Editor::new(Buffer::from_text("a\nb\nc\n"));
    e.reresolve_indents();
    assert_eq!(
        e.cur().indent.width_source,
        crate::editor::document::IndentSource::Configured
    );
    e.feed_text("jI   ");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("jI      ");
    e.feed(strop_core::frontend_input::Key::Esc);
    assert_eq!(e.buf().text().to_string(), "a\n   b\n      c\n");
    e.tab_size_command("auto");
    assert_eq!(e.cur().indent.width, 3);
    assert_eq!(
        e.cur().indent.width_source,
        crate::editor::document::IndentSource::Detected
    );
}

/// Indent detection RFC, the finish line: every file of the cause table
/// opens with the indentation of its "wanted" column — its lines first,
/// then its language's row, then the configuration.
#[test]
fn every_cause_resolves_to_its_wanted_indent() {
    use crate::config::IndentStyle::{Spaces, Tabs};
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/indent");
    let cases = [
        ("01-yaml-glob.yml", Spaces, 2),
        ("02-c-deref.c", Spaces, 2),
        ("03-py-rawstring.py", Spaces, 2),
        ("04-go-three-lines.go", Tabs, 4),
        ("05-Makefile", Tabs, 4),
        ("06-rust-quote-char.rs", Spaces, 2),
        ("07-md-numbered.md", Spaces, 2),
        ("08-gnu-style.c", Spaces, 2),
        ("09-empty.yml", Spaces, 2),
        ("10-lua-comment-quote.lua", Spaces, 2),
        ("12-mixed-half.rs", Spaces, 4),
        ("13-sh-glob.sh", Spaces, 2),
        ("14-google-cpp.cc", Spaces, 2),
        ("15-vimscript.vim", Spaces, 2),
        ("16-py-tiny.py", Spaces, 4),
        ("17-json-tiny.json", Spaces, 2),
        ("18-lean-tiny.lean", Spaces, 2),
        ("19-leading-inline-comment.c", Tabs, 4),
        ("20-rust-rawstring.rs", Spaces, 4),
        ("21-py-one-stray.py", Spaces, 4),
        ("22-rs-one-stray.rs", Spaces, 4),
        ("23-py-stray-two.py", Spaces, 4),
    ];
    let mut e = Editor::new(Buffer::from_text(""));
    let directory = tempfile::tempdir().unwrap();
    for (name, style, width) in cases {
        // the Makefile row matches by filename: open it under its own name
        let path = match name.strip_prefix("05-") {
            Some(make) => {
                let path = directory.path().join(make);
                std::fs::copy(fixtures.join(name), &path).unwrap();
                path
            }
            None => fixtures.join(name),
        };
        e.open_fixture(&path).unwrap();
        let indent = e.cur().indent;
        assert_eq!((indent.style, indent.width), (style, width), "{name}");
    }
}

/// A new empty file takes its language's width: nothing in it to detect.
#[test]
fn a_new_file_takes_its_languages_width() {
    let directory = tempfile::tempdir().unwrap();
    let mut e = Editor::new(Buffer::from_text(""));
    for name in ["new.yml", "new.lean", "new.lua", "new.json"] {
        e.open_fixture(&directory.path().join(name)).unwrap();
        let indent = e.cur().indent;
        assert_eq!(indent.width, 2, "{name}");
        assert_eq!(
            indent.width_source,
            crate::editor::document::IndentSource::Language,
            "{name}"
        );
    }
    e.open_fixture(&directory.path().join("new.go")).unwrap();
    assert_eq!(e.cur().indent.style, crate::config::IndentStyle::Tabs);
    e.open_fixture(&directory.path().join("notes.txt")).unwrap();
    assert_eq!(
        e.cur().indent.width_source,
        crate::editor::document::IndentSource::Configured,
        "an unknown file takes the configuration"
    );
}

/// `[language.<name>]` beats the built-in row and the flat keys, and loses
/// to the file's own lines.
#[test]
fn language_config_sits_between_the_lines_and_the_row() {
    let directory = tempfile::tempdir().unwrap();
    let empty = directory.path().join("empty.rs");
    let two = directory.path().join("two.rs");
    std::fs::write(&two, "fn f() {\n  a;\n}\n").unwrap();
    let mut e = Editor::new(Buffer::from_text(""));
    e.config = crate::config::Config {
        tab_size: 3,
        language: [(
            "rust".to_string(),
            crate::config::LanguageIndent {
                tab_size: Some(6),
                indent_style: Some(crate::config::IndentStyle::Spaces),
            },
        )]
        .into(),
        ..Default::default()
    };
    e.open_fixture(&empty).unwrap();
    assert_eq!(e.cur().indent.width, 6);
    assert_eq!(
        e.cur().indent.width_source,
        crate::editor::document::IndentSource::LanguageConfig
    );
    e.open_fixture(&two).unwrap();
    assert_eq!(e.cur().indent.width, 2, "the file's lines win");
}

/// `indent_detect = false` leaves the language row and the configuration.
#[test]
fn detection_off_still_takes_the_language_row() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tabs.py");
    std::fs::write(&path, "def f():\n\treturn 1\n").unwrap();
    let mut e = Editor::new(Buffer::from_text(""));
    e.config = crate::config::Config {
        indent_detect: false,
        ..Default::default()
    };
    e.open_fixture(&path).unwrap();
    let indent = e.cur().indent;
    assert_eq!(
        (indent.style, indent.width),
        (crate::config::IndentStyle::Spaces, 4)
    );
    assert_eq!(
        indent.style_source,
        crate::editor::document::IndentSource::Language
    );
}

/// A first save gives a scratch buffer a language: its row applies.
#[test]
fn a_first_save_resolves_the_language_row() {
    let directory = tempfile::tempdir().unwrap();
    let mut e = Editor::new(Buffer::from_text("top\n"));
    e.reresolve_indents();
    assert_eq!(e.cur().indent.width, 4);
    let path = directory.path().join("data.yml");
    e.feed_text(&format!(":w {}\r", path.display()));
    e.wait_io().unwrap();
    assert_eq!(e.cur().indent.width, 2);
    assert_eq!(
        e.cur().indent.width_source,
        crate::editor::document::IndentSource::Language
    );
}

/// Indent detection RFC, two widths: a GNU-style file indents by two and
/// draws its tabs eight wide; a shift measures with the tab width, moves by
/// the indent width and writes spaces.
#[test]
fn a_file_storing_eight_columns_as_a_tab_keeps_two_widths() {
    let mut e = Editor::new(Buffer::from_text(
        "f ()\n{\n  if (a)\n    {\n      b ();\n\tc ();\n\t  d ();\n    }\n}\n",
    ));
    e.reresolve_indents();
    let indent = e.cur().indent;
    assert_eq!(indent.style, crate::config::IndentStyle::Spaces);
    assert_eq!((indent.width, indent.tab), (2, 8));
    assert_eq!(
        indent.tab_source,
        crate::editor::document::IndentSource::Detected
    );
    e.feed_text("6G>>");
    assert_eq!(e.buf().line_text(5), "          c ();");
    e.feed_text("j<<");
    assert_eq!(e.buf().line_text(6), "        d ();");
    e.open_explain();
    let text = e.buf().text().to_string();
    assert!(text.contains("tab width: 8 (detected)"), "{text}");
}

/// `:tab-size N` keeps setting both widths, so the habit is unchanged.
#[test]
fn tab_size_sets_both_widths() {
    let mut e = Editor::new(Buffer::from_text("a\n  b\n\t  c\n\t  d\n"));
    e.reresolve_indents();
    assert_eq!(e.cur().indent.tab, 8);
    e.tab_size_command("3");
    let indent = e.cur().indent;
    assert_eq!((indent.width, indent.tab), (3, 3));
    assert_eq!(
        indent.tab_source,
        crate::editor::document::IndentSource::Manual
    );
}
