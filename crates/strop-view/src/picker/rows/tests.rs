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
fn replace_rows_show_the_hit_and_its_delta() {
    let item = grep_item(
        "src/search/query-parser.rs",
        5,
        8,
        13,
        "pub fn retry_request(attempt: usize) -> bool {",
    );
    let t = t();
    let lines = search_rows(
        &t,
        &item,
        Some(&strop_picker::Replacer::new(None, "dispatch_request")),
        false,
        100,
        false,
        4,
    );
    assert_eq!(lines.len(), 2, "one hit row and one delta row");
    let old = line_text(&lines[0]);
    assert!(old.contains("    5  "), "line number: {old:?}");
    assert!(old.contains("retry_request"), "old window: {old:?}");
    assert!(!old.contains("[x]"), "no checkbox vocabulary: {old:?}");
    let new = line_text(&lines[1]);
    assert!(new.contains("dispatch_request"), "new window: {new:?}");
    assert!(!new.contains("retry_request"), "delta, not a copy: {new:?}");
    // common diff roles: `-` old in the deletion role, `+` new in addition
    let old_sign = lines[0].spans.iter().find(|s| s.content == "- ").unwrap();
    assert_eq!(old_sign.style.fg, Some(t.diff_del));
    let new_sign = lines[1].spans.iter().find(|s| s.content == "+ ").unwrap();
    assert_eq!(new_sign.style.fg, Some(t.diff_add));
    // Only the actual hit and replacement receive a tint.
    let tinted = |line: &Line, bg| {
        line.spans
            .iter()
            .filter(|span| span.style.bg == Some(bg))
            .map(|span| span.content.as_ref())
            .collect::<String>()
    };
    assert_eq!(tinted(&lines[0], t.diff_del_bg), "retry_request");
    assert_eq!(tinted(&lines[1], t.diff_add_bg), "dispatch_request");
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
fn excluded_hits_strike_through_in_muted_not_failure_red() {
    let item = grep_item(
        "tests/request-tests.rs",
        5,
        9,
        13,
        "assert!(retry_request(1));",
    );
    let t = t();
    let lines = search_rows(
        &t,
        &item,
        Some(&strop_picker::Replacer::new(None, "dispatch_request")),
        true,
        100,
        false,
        4,
    );
    assert_eq!(
        lines.len(),
        2,
        "the delta slot stays blank for an excluded hit"
    );
    let hit = &lines[0];
    assert!(
        hit.spans
            .iter()
            .any(|span| span.content.contains("retry_request")
                && span.style.add_modifier.contains(Modifier::CROSSED_OUT)
                && span.style.fg == Some(t.muted)),
        "struck through in muted: {hit:?}"
    );
    for line in &lines {
        for span in &line.spans {
            assert_ne!(span.style.fg, Some(t.diff_del), "no deletion red: {span:?}");
            assert_ne!(
                span.style.fg,
                Some(t.diff_add),
                "no addition green: {span:?}"
            );
            assert_ne!(
                span.style.fg,
                Some(crate::style::color(t.id.palette().accent)),
                "no match evidence: {span:?}"
            );
            assert_ne!(
                span.style.fg,
                Some(t.error),
                "not the failure red: {span:?}"
            );
        }
    }
}

#[test]
fn replace_rows_selected_band_covers_the_logical_block() {
    let item = grep_item("a.rs", 1, 1, 3, "foo bar");
    let t = t();
    let lines = search_rows(
        &t,
        &item,
        Some(&strop_picker::Replacer::new(None, "baz")),
        false,
        40,
        true,
        4,
    );
    for line in &lines {
        assert_eq!(line.width(), 40, "the band pads to full width");
        assert_eq!(line.style.bg, Some(t.raised));
    }
    assert!(line_text(&lines[0]).starts_with("╭    1  - foo bar"));
    assert!(line_text(&lines[1]).starts_with("╰       + baz bar"));
}

#[test]
fn replace_rows_keep_the_signs_even_when_the_number_cannot_fit() {
    let item = grep_item("a.rs", 12345, 1, 3, "foo");
    for width in 1..=12 {
        let lines = search_rows(
            &t(),
            &item,
            Some(&strop_picker::Replacer::new(None, "本")),
            false,
            width,
            true,
            4,
        );
        if width >= 6 {
            assert!(line_text(&lines[0]).starts_with("╭- foo"));
            assert!(line_text(&lines[1]).starts_with("╰+ 本"));
        }
        for (line, corner, sign) in [(&lines[0], '╭', '-'), (&lines[1], '╰', '+')] {
            let text = line_text(line);
            assert_eq!(line.width(), usize::from(width));
            assert!(text.contains(sign), "width {width}: {text:?}");
            assert!(
                width == 1 || text.starts_with(corner),
                "width {width}: {text:?}"
            );
        }
    }
}

#[test]
fn replace_rows_empty_replacement_renders_the_deletion() {
    let item = grep_item("a.rs", 1, 1, 3, "foo bar");
    let lines = search_rows(
        &t(),
        &item,
        Some(&strop_picker::Replacer::new(None, "")),
        false,
        60,
        false,
        4,
    );
    let new = line_text(&lines[1]);
    assert!(new.contains("+ "), "{new:?}");
    assert!(
        new.contains("bar"),
        "context survives the deletion: {new:?}"
    );
    assert!(
        !new.contains("foo"),
        "the match is gone from the delta: {new:?}"
    );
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
    let t = t();
    let item = Item {
        badge: None,
        text: "/w/src/editmap.rs:25 E cannot find function `xyz` in this scope".into(),
        payload: Payload::Grep {
            location: strop_workspace::ResourceLocation::local(PathBuf::from("/w/src/editmap.rs")),
            line: 25,
            col: 4,
            match_len: 1,
            line_text: "cannot find function `xyz` in this scope".into(),
        },
        facts: Default::default(),
    };
    let line = diagnostic_row(&t, &item, std::path::Path::new("/w"), 80, true);
    let text = line_text(&line);
    assert!(text.starts_with("▌ ● cannot find function"), "{text:?}");
    assert!(text.trim_end().ends_with("src/editmap.rs:25"), "{text:?}");
    assert!(!text.contains("/w/"), "{text:?}");
    let glyph = line.spans.iter().find(|s| s.content.contains('●')).unwrap();
    assert_eq!(glyph.style.fg, Some(t.error));
    assert_eq!(line.width(), 80);
    for width in 0..40 {
        assert!(
            diagnostic_row(&t, &item, std::path::Path::new("/w"), width, false).width()
                <= width as usize
        );
    }
}

#[test]
fn source_rows_are_total_and_cell_bounded_at_degenerate_widths() {
    let t = t();
    let item = grep_item("src/界界/é.rs", 123, 5, 0, "界 é");
    for width in 0..30 {
        for line in search_rows(&t, &item, None, false, width, true, 3)
            .into_iter()
            .chain(search_rows(
                &t,
                &item,
                Some(&strop_picker::Replacer::new(None, "界")),
                false,
                width,
                true,
                3,
            ))
        {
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
/// on the list reads: a file header over its first hit, then each hit, a
/// second line each while With shows.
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
            let plan = lines(&picker, replace, usize::from(height));
            assert_eq!(
                plan.len(),
                (3 - scroll_top) * (1 + usize::from(replace)) + if scroll_top < 2 { 2 } else { 1 },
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
                    Part::Row(0) => assert!(
                        drawn.contains(&format!(" {number}  ")),
                        "hit at {y}: {drawn:?}"
                    ),
                    Part::Row(_) => assert!(drawn.contains("+ "), "delta at {y}: {drawn:?}"),
                }
            }
            // nothing is drawn below the plan
            assert!((plan.len()..usize::from(height))
                .all(|y| text(u16::try_from(y).unwrap()).trim().is_empty()));
        }
    }
}
