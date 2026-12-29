use crate::editor::Editor;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer as Grid;
use ratatui::style::Modifier;
use ratatui::Terminal;
use strop_core::Buffer;
use strop_engine::view::{Card, CardRow};

fn card_grid(editor: &mut Editor, columns: u16, rows: u16) -> Grid {
    let mut term = Terminal::new(TestBackend::new(columns, rows)).unwrap();
    term.draw(|frame| crate::paint_editor(editor, frame))
        .unwrap();
    term.backend().buffer().clone()
}

fn line(grid: &Grid, row: u16) -> String {
    crate::row_symbols(grid, row).collect()
}

fn draw_card(card: &Card, columns: u16) -> Grid {
    let mut terminal = Terminal::new(TestBackend::new(columns, 14)).unwrap();
    terminal
        .draw(|frame| {
            let area = frame.area();
            frame.buffer_mut().set_style(
                area,
                ratatui::style::Style::default().add_modifier(Modifier::ITALIC),
            );
            super::render_which_key(Some(card), None, &crate::tokens(), frame, None);
        })
        .unwrap();
    terminal.backend().buffer().clone()
}

/// A hand-built value paints without an editor. No inherited emphasis, no
/// keycaps, no colour change between a key and its label.
#[test]
fn the_card_paints_from_a_value_without_an_editor() {
    let card = Card {
        title: "goto".to_owned(),
        rows: vec![
            CardRow::new("g", "top of file"),
            CardRow {
                live: false,
                ..CardRow::new("e", "end of word")
            },
        ],
    };
    let grid = draw_card(&card, 60);
    let t = crate::tokens();
    assert!(line(&grid, 10).starts_with("─ goto ─"));
    assert!(line(&grid, 11).starts_with("  g  top of file"));
    assert!(line(&grid, 12).starts_with("  e  end of word (soon)"));
    assert_eq!(grid[(0, 10)].fg, t.guide);
    assert!(grid[(2, 10)].modifier.contains(Modifier::BOLD));
    for (y, key_fg, label_fg) in [(11, t.text, t.secondary), (12, t.muted, t.muted)] {
        let key = &grid[(2, y)];
        let label = &grid[(5, y)];
        assert_eq!((key.fg, label.fg), (key_fg, label_fg));
        assert_eq!((key.bg, label.bg), (t.surface, t.surface));
        assert_eq!(key.modifier, Modifier::BOLD);
        assert!(label.modifier.is_empty());
    }
    assert!(
        grid[(2, 13)].modifier.contains(Modifier::ITALIC),
        "modeline untouched"
    );
}

#[test]
fn git_card_lists_verbs() {
    let mut e = crate::test_editor(Buffer::from_text("x\n"));
    e.feed_text(" g");
    let frame = crate::frame_string(&mut e, 80, 24).unwrap();
    for verb in [
        "g  status",
        "c  commit",
        "b  branches",
        "l  log",
        "h  file history",
        "B  toggle blame",
        "s  stage hunk",
        "u  unstage hunk",
        "X  discard hunk",
        "p  preview hunk",
    ] {
        assert!(
            frame.lines().any(|line| line.trim() == verb),
            "git card missing {verb:?}: {frame}"
        );
    }
    assert!(!frame.contains("(:wq"), "long description belongs to help");
}

/// `gm` names the range, then the marks with their landing lines.
#[test]
fn mark_card_lists_live_marks() {
    let mut e = crate::test_editor(Buffer::from_text(
        "fn main() {}\nlet x = 1;\nfn helper() {}\n",
    ));
    e.feed_text("jgma");
    e.feed_text("jgmb");
    e.feed_text("gggm");
    let frame = crate::frame_string(&mut e, 80, 24).unwrap();
    assert!(frame.contains("a-z  set mark"), "{frame}");
    assert!(!frame.contains("<a>"), "no table token leaks: {frame}");
    assert!(frame.contains(":2  let x = 1;"), "mark a row: {frame}");
    assert!(frame.contains(":3  fn helper() {}"), "mark b row: {frame}");
    e.feed(strop_core::frontend_input::Key::Esc);
    e.feed_text("'");
    let frame = crate::frame_string(&mut e, 80, 24).unwrap();
    assert!(frame.contains("a-z  marked line"), "{frame}");
    assert!(frame.contains(":2  let x = 1;"), "{frame}");
}

#[test]
fn mark_card_without_marks_shows_the_range() {
    let mut e = crate::test_editor(Buffer::from_text("x\n"));
    e.feed_text("gm");
    let grid = card_grid(&mut e, 80, 24);
    assert!(line(&grid, 21).starts_with("─ gm ─"));
    assert_eq!(line(&grid, 22).trim(), "a-z  set mark");
}

#[test]
fn visual_space_card_lists_visual_rows() {
    let mut e = crate::test_editor(Buffer::from_text("x\n"));
    e.feed_text("v ");
    let frame = crate::frame_string(&mut e, 80, 24).unwrap();
    assert!(frame.contains("m  selections …"), "{frame}");
    assert!(frame.contains("g  git …"), "{frame}");
    assert!(!frame.contains("f  file"), "{frame}");
}

#[test]
fn pane_card_collapses_the_digit_range() {
    let mut e = crate::test_editor(Buffer::from_text("x\n"));
    e.feed_text(" w");
    let frame = crate::frame_string(&mut e, 100, 24).unwrap();
    assert!(frame.contains("1-9  focus pane"), "{frame}");
    assert_eq!(frame.matches("focus pane").count(), 1, "{frame}");
}

#[test]
fn leader_card_flows_into_three_named_columns_in_group_order() {
    let mut e = crate::test_editor(Buffer::from_text("x\n"));
    e.feed_text(" ");
    let grid = card_grid(&mut e, 100, 30);
    assert!(line(&grid, 19).starts_with("─ space ─"));
    let groups = line(&grid, 20);
    assert_eq!(
        groups.split_whitespace().collect::<Vec<_>>(),
        ["Find", "Code", "Workspace"]
    );
    for (group, choice) in [
        ("Find", "f  file"),
        ("Code", "a  actions here"),
        ("Workspace", "g  git …"),
    ] {
        let x = groups.find(group).unwrap();
        assert_eq!(grid[(x as u16, 20)].fg, crate::tokens().muted);
        assert!(line(&grid, 21)[x..].starts_with(choice));
    }
    assert_eq!(line(&grid, 28).trim(), "j  jump list");
    let text = crate::grid_text(&grid, 29);
    for hint in crate::keymap::children_of(" ", crate::editor::Mode::Normal) {
        let choice = format!("{}  {}", hint.key, hint.label);
        assert!(text.contains(&choice), "missing {choice:?}: {text}");
    }
}

#[test]
fn g_fits_five_groups_without_folding_the_implementation_aliases() {
    let mut e = crate::test_editor(Buffer::from_text("x\n"));
    e.feed_text("g");
    let grid = card_grid(&mut e, 100, 30);
    assert!(line(&grid, 17).starts_with("─ g ─"));
    let groups = line(&grid, 18);
    assert_eq!(
        groups.split_whitespace().collect::<Vec<_>>(),
        ["Go", "to", "Move", "Change", "Select", "More"]
    );
    assert!(line(&grid, 22).starts_with("  I   implementers"));
    assert!(line(&grid, 23).starts_with("  ri  implementations"));
    let keys = (19..29)
        .map(|y| {
            (0..100)
                .filter(|&x| {
                    grid[(x, y)].modifier.contains(Modifier::BOLD)
                        && (x == 0 || !grid[(x - 1, y)].modifier.contains(Modifier::BOLD))
                })
                .count()
        })
        .sum::<usize>();
    assert_eq!(keys, 42);
    assert!(!crate::grid_text(&grid, 29).contains(" more"));
}

#[test]
fn descriptions_never_clip_mid_grapheme() {
    let card = Card {
        title: "registers".into(),
        rows: vec![CardRow::new("a", "alpha e\u{301}界界 omega")],
    };
    let wide = draw_card(&card, 100);
    assert_eq!(line(&wide, 12).trim(), "a  alpha e\u{301}界界 omega");
    let narrow = draw_card(&card, 14);
    assert_eq!(line(&narrow, 12).trim(), "a  alpha e\u{301}…");
}

#[test]
fn overflow_reads_an_exact_count_in_the_key_column() {
    for (prefix, count) in [(" ", 9), ("g", 31)] {
        let mut e = crate::test_editor(Buffer::from_text("x\n"));
        e.feed_text(prefix);
        let grid = card_grid(&mut e, 48, 30);
        let footer = line(&grid, 28);
        assert_eq!(footer.trim_end(), format!("  +{count} more"));
        assert_eq!(
            line(&grid, 27).find(|c: char| !c.is_whitespace()),
            footer.find('+')
        );
    }
}

#[test]
fn the_full_width_card_docks_against_the_statusline_or_echo() {
    for (columns, rows) in [(80, 24), (140, 40), (60, 8), (44, 12)] {
        let mut e = crate::test_editor(Buffer::from_text("x\n"));
        e.feed_text(" ");
        let grid = card_grid(&mut e, columns, rows);
        let top = (0..rows)
            .find(|&y| line(&grid, y).starts_with("─ space ─"))
            .unwrap();
        assert!(line(&grid, top).ends_with('─'));
        assert!(rows - 1 - top <= rows / 2);
        for y in top..rows - 1 {
            assert!((0..columns).all(|x| grid[(x, y)].bg == crate::tokens().surface));
        }
        assert!(!line(&grid, rows - 2).trim().is_empty());
        assert!(line(&grid, rows - 1).contains("PENDING"));
    }
    let mut e = crate::test_editor(Buffer::from_text("x\n"));
    e.feed_text(" ");
    e.set_message("a live message");
    let grid = card_grid(&mut e, 80, 24);
    assert!(line(&grid, 22).contains("a live message"));
    assert_eq!(line(&grid, 21).trim(), "j  jump list");
}

#[test]
fn card_and_echo_both_step_above_the_caret_line() {
    let text: String = (1..=15).map(|i| format!("line {i}\n")).collect();
    let mut e = crate::test_editor(Buffer::from_text(&text));
    e.feed_text("Gg");
    e.set_message("a live message");
    let grid = card_grid(&mut e, 48, 10);
    let caret = (0..9)
        .find(|&y| line(&grid, y).contains("line 15"))
        .expect("the cursor line remains visible");
    let echo = (0..9)
        .find(|&y| line(&grid, y).contains("a live message"))
        .expect("the echo remains visible");
    let footer = (0..9)
        .find(|&y| line(&grid, y).contains(" more"))
        .expect("the card has a footer");
    assert!(footer < caret && footer < echo);
    assert!(line(&grid, 9).contains("PENDING"));
}
