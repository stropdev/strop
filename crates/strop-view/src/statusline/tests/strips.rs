//! The nine modeline strip states. Use paint values for combinations a
//! headless fixture cannot manufacture (SSH, failed LSP, diagnostics); the
//! two key rows come from their real input owners.
use super::{editor, render, tokens, Rect, Terminal, TestBackend};
use ratatui::style::Modifier;
use strop_engine::editor::paint_view::bottom_row;
use strop_paint::{BottomRow, Chip, ChipTone, StatusLine};

fn ledger() -> StatusLine {
    let e = editor("", Some("/w/src/ledger.rs"));
    let BottomRow::Status(mut status) = bottom_row(&e).unwrap() else {
        panic!("expected file")
    };
    status.git_context = "main".into();
    status.worktree_dirty = true;
    status.scope = Some((vec!["impl Ledger".into(), "push".into()], 18));
    status.lines = 42;
    status.line = 18;
    status.col = 14;
    status
}

fn states() -> Vec<BottomRow> {
    let base = ledger();
    let mut search = base.clone();
    search.search = Some((2, 7));
    let mut pending = base.clone();
    pending.mode_chip = Chip {
        label: "PENDING",
        tone: ChipTone::Pending,
    };
    pending.spec = "2d".into();
    let mut insert = base.clone();
    insert.mode_chip = Chip {
        label: "INSERT",
        tone: ChipTone::Insert,
    };
    insert.dirty = true;
    insert.errors = 1;
    insert.warnings = 1;
    let mut visual = base.clone();
    visual.mode_chip = Chip {
        label: "V-LINE",
        tone: ChipTone::Visual,
    };
    visual.visual_lines = Some(11);
    visual.line = 16;
    visual.col = 1;
    let mut failure = base.clone();
    failure.failed_servers = 1;
    failure.indent = "Spaces:2".into();
    let mut recording = base.clone();
    recording.namespace = "ssh:buildbox".into();
    recording.rec = "rec @q".into();
    let mut rows: Vec<_> = [base, search, pending, insert, visual, failure, recording]
        .into_iter()
        .map(BottomRow::Status)
        .collect();
    let mut e = editor("", None);
    e.terminal_fixture_at(
        strop_workspace::ResourceLocation::local("/w/tally".into()),
        &[("ready", strop_terminal::model::Style::default())],
        strop_terminal::model::Phase::Running,
    );
    e.feed_text("i");
    let BottomRow::Keys(mut terminal) = bottom_row(&e).unwrap() else {
        panic!("expected terminal")
    };
    terminal.right = Some("main*".into());
    terminal.position = Some("8:3".into());
    rows.push(BottomRow::Keys(terminal));
    let root = tempfile::tempdir().unwrap();
    for file in ["ledger.rs", "report.rs"] {
        std::fs::write(root.path().join(file), "").unwrap();
    }
    let mut e =
        crate::editor::Editor::new_in(strop_core::Buffer::from_text(""), root.path().to_owned());
    e.open_picker(strop_picker::Listing::Files);
    e.wait_picker();
    rows.push(bottom_row(&e).unwrap());
    rows
}

/// Exact rows, including spacing and edge padding. The compact rule (#1038)
/// beats the 48-column Normal sketch. Files offers the live split bindings (#1039).
#[test]
fn all_nine_states_at_the_three_design_widths() {
    let rows = states();
    let t = tokens();
    for columns in [100, 80, 48] {
        let mut terminal = Terminal::new(TestBackend::new(columns, 9)).unwrap();
        terminal
            .draw(|frame| {
                for (y, row) in rows.iter().enumerate() {
                    render(Some(row), &t, frame, Rect::new(0, y as u16, columns, 1));
                }
            })
            .unwrap();
        let grid = terminal.backend().buffer();
        let compact = columns == 48;
        let path = if compact {
            "ledger.rs"
        } else {
            "src/ledger.rs"
        };
        let scope = if compact {
            ""
        } else {
            "  impl Ledger › push"
        };
        let left = |chip, prefix, dirty| format!("{chip} {prefix}{path}{dirty}{scope}");
        let normal = left("  NORMAL  ", "", "");
        let right = |facts: &str| {
            if compact {
                "18:14 ".to_string()
            } else {
                format!("{facts}main*  18:14 ")
            }
        };
        let files = match columns {
            100 => "  FILES     enter open   alt-v right   alt-s below   ↑↓ move   ^space filters   ^c close   esc keys",
            80 => "  FILES     enter open   alt-v right   alt-s below   ^c close   esc keys",
            _ => "  FILES     enter open   ^c close   esc keys",
        };
        let expected = [
            (normal.clone(), right("")),
            (normal.clone(), right("2/7  ")),
            (
                left(" PENDING  ", "", ""),
                if compact {
                    "2d        18:14 ".into()
                } else {
                    right("2d        ")
                },
            ),
            (left("  INSERT  ", "", " ●"), right("●1 ▲1  ")),
            (
                left("  V-LINE  ", "", ""),
                if compact {
                    "16:1  "
                } else {
                    "11 lines  main*  16:1  "
                }
                .into(),
            ),
            (
                normal,
                if compact {
                    "LSP!  18:14 ".into()
                } else {
                    right("LSP!  Spaces:2  ")
                },
            ),
            (
                match columns {
                    100 => left("  NORMAL  ", "ssh:buildbox  ", ""),
                    80 => "  NORMAL   ssh:buildbox  ledger.rs  impl Ledger › push".into(),
                    _ => "  NORMAL   ssh:buildbox ledger.rs".into(),
                },
                if compact {
                    "rec @q  18:14 ".into()
                } else {
                    right("rec @q  ")
                },
            ),
            (
                if compact {
                    " TERMINAL   ctrl-\\ ctrl-n editor"
                } else {
                    " TERMINAL  sh in tally  ctrl-\\ ctrl-n back to the editor keys"
                }
                .into(),
                "main*  8:3 ".into(),
            ),
            (files.into(), String::new()),
        ];
        for (y, (left, right)) in expected.iter().enumerate() {
            let gap = usize::from(columns)
                - strop_paint::clip::width(left)
                - strop_paint::clip::width(right);
            let shown: String = crate::row_symbols(grid, y as u16).collect();
            assert_eq!(
                shown,
                format!("{left}{}{right}", " ".repeat(gap)),
                "{columns} row {y}"
            );
        }
        let name = if compact { 11 } else { 15 };
        assert_eq!(grid[(name, 0)].fg, t.text);
        assert!(grid[(name, 0)].modifier.contains(Modifier::BOLD));
        assert_eq!(grid[(0, 2)].bg, t.mode_pending);
        assert_eq!(grid[(0, 3)].bg, t.mode_insert);
        assert_eq!(grid[(0, 4)].bg, t.mode_visual);
        assert_eq!(grid[(0, 7)].bg, t.mode_terminal);
        assert_eq!(grid[(0, 8)].bg, t.mode_insert);
        assert_eq!(grid[(12, 8)].fg, t.text);
        assert!(grid[(12, 8)].modifier.contains(Modifier::BOLD));
        assert_eq!(grid[(18, 8)].fg, t.muted);
        if !compact {
            assert_eq!(grid[(11, 0)].fg, t.muted);
            assert_eq!(grid[(38, 0)].fg, t.faint);
            assert_eq!(grid[(40, 0)].fg, t.secondary);
            assert_eq!(grid[(columns - 23, 2)].fg, t.text);
            assert_eq!(grid[(columns - 20, 3)].fg, t.error);
            assert_eq!(grid[(columns - 29, 5)].fg, t.error);
        }
    }
}
