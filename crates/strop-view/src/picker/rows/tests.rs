use super::*;
use std::path::PathBuf;
use strop_picker::{Item, Payload};

fn t() -> Tokens {
    Tokens::new(strop_core::theme::ThemeId::Copper)
}

fn sym(name: &str, container: &str, line: usize, kind: &str) -> Item {
    Item {
        badge: Some(kind.to_owned().into()),
        text: format!("{name}  {container} · :{line}"),
        payload: Payload::Grep {
            location: strop_workspace::ResourceLocation::local(PathBuf::from("/p/net.cpp")),
            line,
            col: 1,
            match_len: 1,
            line_text: "".into(),
        },
        facts: Default::default(),
    }
}

fn line_text(line: &Line) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn symbol_row_aligns_names_and_keeps_container_when_it_fits() {
    let item = sym("retry_request", "net :: RequestDispatcher", 5, "meth");
    let line = symbol_row(&t(), &item, &[], 80, false);
    let text = line_text(&line);
    assert!(text.contains(" meth   "), "fixed chip slot: {text:?}");
    assert!(text.contains("retry_request"), "{text:?}");
    assert!(
        text.contains("net :: RequestDispatcher"),
        "container kept at width: {text:?}"
    );
    assert!(
        text.trim_end().ends_with(":5"),
        "location at the right: {text:?}"
    );
    // name starts at one column across kinds
    let a = symbol_row(&t(), &sym("a", "", 1, "fn"), &[], 80, false);
    let b = symbol_row(&t(), &sym("b", "", 1, "variant"), &[], 80, false);
    assert_eq!(line_text(&a).find('a'), line_text(&b).find('b'));
}

fn grep_item(path: &str, line: usize, col: usize, len: usize, text: &str) -> Item {
    Item {
        badge: None,
        text: text.into(),
        payload: Payload::Grep {
            location: strop_workspace::ResourceLocation::local(PathBuf::from(path)),
            line,
            col,
            match_len: len,
            line_text: text.into(),
        },
        facts: Default::default(),
    }
}

#[test]
fn replace_rows_show_one_inline_edit_and_tint_only_the_two_sides() {
    let item = grep_item(
        "src/search/query-parser.rs",
        5,
        8,
        13,
        "pub fn retry_request(attempt: usize) -> bool {",
    );
    let t = t();
    let replacer = strop_picker::Replacer::new(None, "dispatch_request");
    let row = search_row(
        &t,
        &item,
        SearchMode::With(Some(&replacer)),
        false,
        100,
        true,
        4,
    );
    assert_eq!(
        line_text(&row).trim_end(),
        "▌    5  pub fn retry_request→dispatch_request(attempt: usize) -> bool {"
    );
    assert_eq!(row.width(), 100);
    assert_eq!(row.style.bg, Some(t.raised));
    let tinted = |bg| {
        row.spans
            .iter()
            .filter(|span| span.style.bg == Some(bg))
            .map(|span| span.content.as_ref())
            .collect::<String>()
    };
    assert_eq!(tinted(t.diff_del_bg), "retry_request");
    assert_eq!(tinted(t.diff_add_strong_bg), "dispatch_request");
}

/// U7: a file header once per group — relative path left, the hit
/// count right — in text and secondary, never a checkbox.
#[test]
fn file_headers_name_the_relative_path_and_hit_count() {
    let t = t();
    let location = strop_workspace::ResourceLocation::local(PathBuf::from("/w/docs/remote.md"));
    let line = file_header(&t, &location, std::path::Path::new("/w"), Some(3), 60);
    let text = line_text(&line);
    assert!(text.starts_with(" docs/remote.md ───"), "{text:?}");
    assert!(text.trim_end().ends_with("─ 3"), "{text:?}");
    assert!(!text.contains("/w/"), "workspace-relative: {text:?}");
    assert_eq!(line.width(), 60);
    // a ruled heading: directory secondary, name bold text, leader faint
    let style = |needle: &str| {
        line.spans
            .iter()
            .find(|s| s.content.as_ref() == needle)
            .unwrap_or_else(|| panic!("{needle:?} in {text:?}"))
            .style
    };
    assert_eq!(style("docs/").fg, Some(t.secondary));
    assert_eq!(style("remote.md").fg, Some(t.text));
    assert!(style("remote.md").add_modifier.contains(Modifier::BOLD));
    let leader = line
        .spans
        .iter()
        .find(|s| s.content.contains('─'))
        .expect("leader");
    assert_eq!(leader.style.fg, Some(t.faint));
    // narrow (0100 §3.9): the leader outranks the directory, which is
    // cut from the left; tighter still, the gap is plain
    let tight = file_header(&t, &location, std::path::Path::new("/w"), Some(3), 20);
    assert_eq!(line_text(&tight), " …s/remote.md ─── 3 ");
    let tighter = file_header(&t, &location, std::path::Path::new("/w"), Some(3), 16);
    assert_eq!(line_text(&tighter), " …/remote.md  3 ");
}

#[test]
fn remote_file_headers_lead_with_the_authority_and_clip_the_path_first() {
    let t = t();
    let endpoint = strop_workspace::RemoteEndpoint::parse("ssh://dev@box:2299").unwrap();
    let location = strop_workspace::ResourceLocation::remote(
        endpoint,
        PathBuf::from("/home/dev/proj/notes.txt"),
    );
    let line = file_header(&t, &location, std::path::Path::new("/w"), Some(1), 60);
    let text = line_text(&line);
    assert!(
        text.starts_with(" ssh:box /home/dev/proj/notes.txt ───"),
        "{text:?}"
    );
    assert!(!text.contains("ssh://"), "{text:?}");
    let authority = &line.spans[1];
    assert_eq!(authority.content, "ssh:box ");
    assert_eq!(authority.style.fg, Some(t.muted));
    assert_eq!(line.spans[2].content, "/home/dev/proj/");
    assert_eq!(line.spans[3].content, "notes.txt");
    assert!(line.spans[3].style.add_modifier.contains(Modifier::BOLD));
    // narrow: the host and the name survive, the directory elides and an
    // absolute one keeps its leading `/` ahead of the `…`
    let narrow = file_header(&t, &location, std::path::Path::new("/w"), Some(1), 30);
    let text = line_text(&narrow);
    assert_eq!(text, " ssh:box /…oj/notes.txt ─── 1 ", "{text:?}");
    assert_eq!(narrow.width(), 30);
    let narrower = file_header(&t, &location, std::path::Path::new("/w"), Some(1), 26);
    assert_eq!(line_text(&narrower), " ssh:box notes.txt ──── 1 ");
}

#[test]
fn buffer_rows_split_the_directory_from_the_name_and_keep_terminals_whole() {
    let t = t();
    let mut arena: strop_core::id::Arena<strop_core::id::DocumentKind, ()> =
        strop_core::id::Arena::default();
    let file = Item {
        badge: None,
        text: "crates/strop/src/render/card.rs".into(),
        payload: Payload::Buffer(arena.try_insert(()).unwrap()),
        facts: Default::default(),
    };
    let line = buffer_row(&t, &file, &[], 60, false);
    assert_eq!(
        line_text(&line).trim_end(),
        "  crates/strop/src/render/card.rs"
    );
    let dir = &line.spans[2];
    let name = &line.spans[3];
    assert_eq!(dir.content, "crates/strop/src/render/");
    assert_eq!(dir.style.fg, Some(t.secondary));
    assert_eq!(name.content, "card.rs");
    assert_eq!(name.style.fg, Some(t.text));
    assert!(!name.style.add_modifier.contains(Modifier::BOLD));
    let terminal = Item {
        badge: Some("!".into()),
        text: "term:///w//1:sh · running".into(),
        payload: Payload::Buffer(arena.try_insert(()).unwrap()),
        facts: Default::default(),
    };
    let line = buffer_row(&t, &terminal, &[], 60, false);
    assert_eq!(line.spans[2].content, "term:///w//1:sh");
    assert_eq!(line.spans[2].style.fg, Some(t.text));
    assert_eq!(line.spans[3].content, " · running");
    assert_eq!(line.spans[3].style.fg, Some(t.muted));
}

#[test]
fn excluded_hits_keep_the_source_and_a_right_aligned_label_instead_of_an_edit() {
    let item = grep_item(
        "tests/request-tests.rs",
        5,
        9,
        13,
        "assert!(retry_request(1));",
    );
    let t = t();
    let replacer = strop_picker::Replacer::new(None, "dispatch_request");
    for width in [32, 48, 100] {
        let hit = search_row(
            &t,
            &item,
            SearchMode::With(Some(&replacer)),
            true,
            width,
            false,
            4,
        );
        let text = line_text(&hit);
        assert!(text.ends_with("left out "), "{text:?}");
        assert!(!text.contains('→'));
        if width >= 48 {
            assert!(text.contains("assert!(retry_request(1));"));
        }
        for span in &hit.spans {
            assert_ne!(span.style.fg, Some(t.diff_del));
            assert_ne!(span.style.fg, Some(t.diff_add));
            assert!(!span.style.add_modifier.contains(Modifier::CROSSED_OUT));
        }
    }
    let plain = search_row(&t, &item, SearchMode::Find, true, 60, false, 4);
    assert!(plain
        .spans
        .iter()
        .any(|span| span.content.contains("retry_request")
            && span.style.add_modifier.contains(Modifier::CROSSED_OUT)));
}

#[test]
fn replace_rows_keep_both_sides_before_the_number_or_context() {
    let item = grep_item("a.rs", 12345, 1, 3, "foo");
    let replacer = strop_picker::Replacer::new(None, "本");
    for width in 0..=24 {
        let line = search_row(
            &t(),
            &item,
            SearchMode::With(Some(&replacer)),
            false,
            width,
            true,
            4,
        );
        let text = line_text(&line);
        assert_eq!(line.width(), usize::from(width));
        if width >= 7 {
            assert!(text.contains("foo→本"), "width {width}: {text:?}");
        } else if width >= 2 {
            assert!(text.contains('→'), "width {width}: {text:?}");
        }
    }
    let long = grep_item(
        "a.rs",
        1,
        10,
        20,
        "a prefix abcdefghijklmnopqrst then context",
    );
    let new = strop_picker::Replacer::new(None, "ABCDEFGHIJKLMNOPQRST");
    let hit = search_row(
        &t(),
        &long,
        SearchMode::With(Some(&new)),
        false,
        24,
        true,
        4,
    );
    assert_eq!(line_text(&hit), "▌    1  abcdef…→ABCDEFG…");
}

#[test]
fn with_without_an_edit_keeps_match_evidence() {
    let item = grep_item("a.rs", 1, 1, 3, "foo bar");
    let t = t();
    let row = search_row(&t, &item, SearchMode::With(None), false, 60, false, 4);
    assert_eq!(line_text(&row).trim_end(), "     1  foo bar");
    assert!(row
        .spans
        .iter()
        .any(|span| span.content == "foo" && span.style.bg == Some(t.pair)));
}

#[test]
fn theme_rows_use_registry_labels_six_swatches_and_the_applied_mark() {
    for id in strop_core::theme::ThemeId::ALL {
        let t = Tokens::new(id);
        let line = theme_row(&t, id, &[], 48, false);
        let text = line_text(&line);
        assert!(text.contains(id.label()), "{} label: {text:?}", id.name());
        assert!(text.contains(" ●"), "{} applied: {text:?}", id.name());
        assert!(!text.contains(id.description()), "{} row", id.name());
        let palette = id.palette();
        let expected = [
            palette.bg.base,
            palette.bg.surface,
            palette.fg.text,
            palette.fg.secondary,
            palette.syn.keyword,
            palette.syn.string,
        ];
        let swatches: Vec<_> = line.spans.iter().filter(|s| s.content == "■").collect();
        assert_eq!(swatches.len(), 6);
        for (span, role) in swatches.iter().zip(expected) {
            assert_eq!(span.style.fg, Some(crate::style::color(role)));
        }
    }
}

#[test]
fn theme_selection_band_is_independent_of_applied_mark() {
    let t = t(); // the Copper tokens: Copper is applied
    let selected = theme_row(&t, strop_core::theme::ThemeId::Alder, &[], 48, true);
    assert!(!line_text(&selected).contains('●'));
    assert!(selected
        .spans
        .iter()
        .all(|span| span.style.bg == Some(t.raised)));

    let applied = theme_row(&t, strop_core::theme::ThemeId::Copper, &[], 48, false);
    assert!(line_text(&applied).contains('●'));
    assert!(applied
        .spans
        .iter()
        .all(|span| span.style.bg != Some(t.raised)));
}

#[test]
fn hidden_theme_matches_never_leak_onto_human_labels() {
    let t = t();
    let id = strop_core::theme::ThemeId::CopperLight;
    let canonical_start = id.label().chars().count() + " — ".chars().count();
    let canonical = (canonical_start..canonical_start + id.name().chars().count())
        .map(|column| column as u32)
        .collect::<Vec<_>>();
    let line = theme_row(&t, id, &canonical, 48, false);
    let highlighted = line
        .spans
        .iter()
        .filter(|span| {
            span.style.add_modifier.contains(Modifier::BOLD)
                && span.content.chars().any(char::is_alphanumeric)
        })
        .map(|span| span.content.as_ref())
        .collect::<String>();
    assert!(
        highlighted.is_empty(),
        "hidden match painted {highlighted:?}"
    );

    let visible = theme_row(&t, id, &[0, 1, 2, 3], 48, false);
    let highlighted = visible
        .spans
        .iter()
        .filter(|span| {
            span.style.add_modifier.contains(Modifier::BOLD)
                && span.content.chars().any(char::is_alphanumeric)
        })
        .map(|span| span.content.as_ref())
        .collect::<String>();
    assert_eq!(highlighted, "Copp");
}

#[test]
fn tiny_theme_rows_drop_swatches_before_identity() {
    let t = Tokens::new(strop_core::theme::ThemeId::CopperLight);
    let id = strop_core::theme::ThemeId::CopperLight;
    let narrow = theme_row(&t, id, &[], 17, true);
    let text = line_text(&narrow);
    assert!(text.contains('●'), "applied mark: {text:?}");
    assert!(text.contains("Copper"), "label prefix: {text:?}");
    assert!(!text.contains('■'), "decoration must yield: {text:?}");
    for width in 0..24 {
        assert!(theme_row(&t, id, &[], width, true).width() <= width as usize);
    }
}

/// U8: diagnostics rows read severity, message, then the location.
#[test]
fn diagnostic_rows_show_severity_message_and_location() {
    use strop_core::id::{ByteColumn, LineIndex};
    let t = t();
    let mut buffer = strop_core::Buffer::from_text("first source line\nxyz();\n");
    buffer.path = Some("/w/src folder/edit map.rs".into());
    let mut editor = crate::editor::Editor::new_in(buffer, "/w".into());
    editor.fixture_insert_diagnostics(
        editor.current(),
        crate::editor::DocumentDiagnostics {
            revision: editor.buf().revision(),
            items: vec![strop_lsp::ResolvedDiag {
                line: LineIndex::new(1),
                col: ByteColumn::new(0),
                end_line: LineIndex::new(1),
                end_col: ByteColumn::new(3),
                severity: strop_lsp::Severity::Error,
                message: "cannot find function `xyz` in this scope".into(),
            }],
        },
    );
    editor.feed_text(" d");
    editor.wait_picker();
    let item = editor.picker().unwrap().picker.current().unwrap();
    let line = diagnostic_row(&t, item, Path::new("/w"), 80, true);
    let text = line_text(&line);
    assert!(text.starts_with("▌ ● cannot find function"), "{text:?}");
    assert!(text.ends_with("src folder/edit map.rs:2"), "{text:?}");
    assert!(!text.contains("/w/"), "{text:?}");
    let glyph = line.spans.iter().find(|s| s.content.contains('●')).unwrap();
    assert_eq!(glyph.style.fg, Some(t.error));
    assert_eq!(line.width(), 80);
    let narrow = line_text(&diagnostic_row(&t, item, Path::new("/w"), 36, true));
    assert!(narrow.starts_with("▌ ● cannot find fun…"), "{narrow}");
    assert!(narrow.ends_with("…edit map.rs:2"), "{narrow}");
    for width in 0..40 {
        assert!(diagnostic_row(&t, item, Path::new("/w"), width, false).width() <= width as usize);
    }

    let frame = crate::frame_string(&mut editor, 140, 30).unwrap();
    let lines: Vec<_> = frame.lines().collect();
    assert!(lines[3].starts_with("▌ ● cannot find function"), "{frame}");
    assert!(
        lines[3].trim_end().ends_with("src folder/edit map.rs:2"),
        "{frame}"
    );
    assert!(lines[5].contains("src folder/edit map.rs:2"), "{frame}");
    assert!(lines[7].contains("xyz();"), "{frame}");
    let short = crate::frame_string(&mut editor, 80, 10).unwrap();
    let lines: Vec<_> = short.lines().collect();
    assert!(lines[0].contains("first source line"), "{short}");
    assert!(lines[7].starts_with("─ diagnostics "), "{short}");
    assert!(lines[8].starts_with("▌ ● cannot find function"), "{short}");

    // A flat exact needle ranks the whole row, including the path. In a
    // Boolean expression both content atoms must match the message (0109).
    editor.paste_bracketed("text:folder");
    editor.wait_picker();
    let ranked = crate::frame_string(&mut editor, 100, 30).unwrap();
    assert!(ranked.contains("▌ ● cannot find function"), "{ranked}");
    editor.paste_bracketed(" AND text:xyz");
    editor.wait_picker();
    let filtered = crate::frame_string(&mut editor, 100, 30).unwrap();
    assert!(filtered.contains("No diagnostics match"), "{filtered}");
    assert!(editor.prepared_view().picker.unwrap().layout.docked);
}

#[test]
fn remote_diagnostic_keeps_the_message_before_the_authority_and_clips_the_path_first() {
    let t = t();
    let message = "unused 界 variable";
    let path = "/w/src directory with many words/edit map.rs";
    let prefix = format!("ssh://dev@box{path}:12 W ");
    let text = format!("{prefix}{message}");
    let item = Item {
        badge: Some("W".into()),
        facts: strop_picker::ItemFacts {
            subject: Some(u32::try_from(prefix.len()).unwrap()..u32::try_from(text.len()).unwrap()),
            ..Default::default()
        },
        text,
        payload: Payload::Remote {
            endpoint: strop_workspace::RemoteEndpoint::parse("ssh://dev@box").unwrap(),
            path: path.into(),
            line: 12,
            col: 3,
        },
    };
    let row = |width| diagnostic_row(&t, &item, Path::new("/w"), width, true);
    let wide = line_text(&row(100));
    assert!(wide.starts_with("▌ ▲ unused 界 variable"), "{wide}");
    assert!(wide.ends_with(&format!("ssh:box {path}:12")), "{wide}");
    assert_eq!(wide.matches("ssh:").count(), 1);
    let clipped = line_text(&row(48));
    assert!(clipped.starts_with("▌ ▲ unused 界 variable"), "{clipped}");
    assert!(clipped.contains("ssh:box /…"), "{clipped}");
    assert!(clipped.ends_with("edit map.rs:12"), "{clipped}");
    assert_eq!(line_text(&row(22)), "▌ ▲ unused 界 variable");
    for width in 0..48 {
        assert!(row(width).width() <= usize::from(width));
    }
}

#[test]
fn source_rows_are_total_and_cell_bounded_at_degenerate_widths() {
    let t = t();
    let item = grep_item("src/界界/é.rs", 123, 5, 0, "界 é");
    for width in 0..30 {
        let replacer = strop_picker::Replacer::new(None, "界");
        for mode in [
            SearchMode::Find,
            SearchMode::With(None),
            SearchMode::With(Some(&replacer)),
        ] {
            let line = search_row(&t, &item, mode, false, width, true, 3);
            assert!(line.width() <= width as usize, "width {width}: {line:?}");
        }
        let line = symbol_row(&t, &sym("界é", "根", 123, "fn"), &[], width, true);
        assert!(line.width() <= width as usize);
        let header = file_header(
            &t,
            &strop_workspace::ResourceLocation::local(PathBuf::from("src/界界/é.rs")),
            std::path::Path::new("/"),
            Some(12),
            width,
        );
        assert!(header.width() <= width as usize);
    }
}

/// The painter draws the lines `strop_paint::results` lays out, which a click
/// on the list reads: one file header, then one line per hit.
#[test]
fn the_painted_search_lines_are_the_ones_a_click_reads() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use strop_paint::results::{lines, Part};
    let items = vec![
        grep_item("src/one.rs", 11, 0, 3, "foo one"),
        grep_item("src/one.rs", 12, 0, 3, "foo two"),
        grep_item("src/two.rs", 13, 0, 3, "foo three"),
    ];
    for replace in [false, true] {
        let mut picker = strop_picker::Picker::search(items.clone(), false, replace);
        let ranking = strop_picker::rank::rank(&picker.filter_request(), || false)
            .unwrap()
            .unwrap();
        assert!(picker.install_ranking(ranking));
        for scroll_top in [0, 1, 2] {
            picker.scroll_top = scroll_top;
            let height = 9;
            let replacer = replace.then(|| strop_picker::Replacer::new(None, "bar"));
            let mut terminal = Terminal::new(TestBackend::new(60, height)).unwrap();
            terminal
                .draw(|frame| {
                    render_results(
                        frame,
                        &t(),
                        Rect::new(0, 0, 60, height),
                        &picker,
                        replacer.as_ref(),
                        Path::new("/"),
                        &|_| 4,
                    );
                })
                .unwrap();
            let buffer = terminal.backend().buffer().clone();
            let text = |y: u16| -> String {
                (0..60)
                    .map(|x| buffer[(x, y)].symbol().to_owned())
                    .collect()
            };
            let plan = lines(&picker, usize::from(height));
            assert_eq!(
                plan.len(),
                (3 - scroll_top) + if scroll_top < 2 { 2 } else { 1 },
                "replace {replace}, top {scroll_top}"
            );
            for (y, line) in plan.iter().enumerate() {
                let drawn = text(u16::try_from(y).unwrap());
                let number = 11 + line.row;
                match line.part {
                    Part::Header => assert!(
                        drawn.contains(".rs") && !drawn.contains(&format!(" {number}  ")),
                        "header at {y}: {drawn:?}"
                    ),
                    Part::Row => {
                        assert!(
                            drawn.contains(&format!(" {number}  ")),
                            "hit at {y}: {drawn:?}"
                        );
                        assert_eq!(drawn.contains("foo→bar"), replace);
                    }
                }
            }
            // nothing is drawn below the plan
            assert!((plan.len()..usize::from(height))
                .all(|y| text(u16::try_from(y).unwrap()).trim().is_empty()));
        }
    }
}
