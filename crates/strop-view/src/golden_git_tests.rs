//! Golden frames for the working-tree surfaces (0096): the status
//! buffer, the commit message buffer and the branch picker, in `copper`
//! and `copper-light` at 140×40 and 80×24. Each scene is a real repository
//! driven through the keys a user presses.
use std::path::Path;

use crate::git_fixtures::{pump_hunks, settle_work, work_fixture};

use super::golden::assert_golden;
use super::golden_tests::{frame, settle_analysis, Settle, SIZES, THEMES};
use crate::editor::Editor;

fn git(root: &Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&done.stderr)
    );
}

/// One staged new file, two modified files and one untracked file.
pub(super) fn change(root: &Path) {
    let lines: String = (1..=20)
        .map(|n| match n {
            2 => "line two\n".to_string(),
            19 => "line nineteen\n".to_string(),
            n => format!("line {n}\n"),
        })
        .collect();
    std::fs::write(root.join("src/lib.rs"), lines).unwrap();
    std::fs::write(root.join("notes.md"), "# notes\n\nstaging is one key.\n").unwrap();
    std::fs::create_dir(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/git.md"), "# Git\n").unwrap();
    std::fs::write(root.join("scratch.txt"), "todo\n").unwrap();
    git(root, &["add", "docs/git.md"]);
}

pub(super) fn keys(editor: &mut Editor, text: &str) {
    editor.feed_text(text);
    settle_work(editor);
}

fn each(name: &str, scene: impl Fn(&Path, &mut Editor) -> Settle) {
    for theme in THEMES {
        for size in SIZES {
            let (root, mut editor) = work_fixture();
            editor.set_theme(theme);
            let mut settle = scene(root.path(), &mut editor);
            let grid = frame(&mut editor, &mut settle, size);
            assert_golden(
                &format!("{name}-{}-{}x{}", theme.name(), size.0, size.1),
                &grid,
            );
        }
    }
}

/// A committed binary file, then changed: the status shows it and its
/// expansion is a note, not a diff.
pub(super) fn change_binary(root: &Path) {
    std::fs::write(root.join("logo.bin"), [0u8, 1, 2, 3, 0, 255]).unwrap();
    git(root, &["add", "logo.bin"]);
    git(root, &["commit", "-qm", "logo"]);
    std::fs::write(root.join("logo.bin"), [0u8, 9, 9, 9, 0, 255, 7]).unwrap();
}

/// `Space g g` with two files expanded — one of them binary — and the
/// cursor in the second hunk (0100 §9).
#[test]
fn status_buffer() {
    each("git-status", |root, editor| {
        change_binary(root);
        change(root);
        keys(editor, " gg");
        keys(editor, "3j=");
        keys(editor, "3j=");
        keys(editor, "]c]c");
        settle_analysis()
    });
}

#[test]
fn status_native_names_draw_one_row_with_aligned_diffstats() {
    let (dir, mut editor) = work_fixture();
    let files = [
        ("a\nb", r"? a\nb"),
        (r"a\nb", r"? a\\nb"),
        ("c\td", r"? c\td"),
        ("ordinary", "? ordinary"),
    ];
    for (i, (name, _)) in files.iter().enumerate() {
        std::fs::write(dir.path().join(name), "line\n".repeat(i + 1)).unwrap();
    }
    keys(&mut editor, " gg");
    let grid = frame(&mut editor, &mut settle_analysis(), (80, 24));
    let row = |y: u16, start: u16, end: u16| -> String {
        (start..end).map(|x| grid[(x, y)].symbol()).collect()
    };
    let heading = (0..24)
        .find(|&y| row(y, 0, 80).contains("Untracked"))
        .unwrap();
    let count_x = (0..80)
        .find(|&x| grid[(x, heading)].symbol() == "4")
        .unwrap();
    for (i, (_, label)) in files.iter().enumerate() {
        let y = heading + 1 + i as u16;
        assert_eq!(row(y, 2, count_x - 4).trim_end(), *label);
        assert_eq!(row(y, count_x - 4, count_x + 1), format!("+{} -0", i + 1));
    }
}

/// `cc` from the status buffer: the message file with its summary and a
/// subject too long for `git log`.
#[test]
fn commit_buffer() {
    each("git-commit", |root, editor| {
        change(root);
        keys(editor, " gg");
        keys(editor, "cc");
        editor.feed_text("i");
        // 80 cells: the subject runs past column 72 and says so
        editor.paste_bracketed(
            "docs: say how staging works, one key per file or hunk, and what a commit buffer.",
        );
        // back to the subject's start, so the frame shows all of it
        editor.feed_text("<esc>0");
        pump_hunks(editor);
        settle_analysis()
    });
}

/// `Space g b`: local branches, then remote ones, then the create row.
#[test]
fn branch_picker() {
    each("git-branches", |root, editor| {
        let origin = tempfile::tempdir().unwrap();
        git(origin.path(), &["init", "-q", "--bare"]);
        git(
            root,
            &[
                "remote",
                "add",
                "origin",
                &origin.path().display().to_string(),
            ],
        );
        git(root, &["branch", "feature/status-buffer"]);
        git(root, &["branch", "fix/blame-gutter"]);
        git(root, &["push", "-q", "origin", "main", "fix/blame-gutter"]);
        keys(editor, " gb");
        editor.wait_picker();
        settle_analysis()
    });
}

/// Replace line two of the working file and expand its status entry.
fn expanded_status(replacement: &str) -> (tempfile::TempDir, Editor) {
    let (root, mut editor) = work_fixture();
    let path = root.path().join("src/lib.rs");
    let before = std::fs::read_to_string(&path).unwrap();
    std::fs::write(path, before.replace("line 2\n", replacement)).unwrap();
    keys(&mut editor, " gg");
    keys(&mut editor, "=");
    (root, editor)
}

fn cells(grid: &ratatui::buffer::Buffer, y: u16, end: u16) -> String {
    (0..end).map(|x| grid[(x, y)].symbol()).collect()
}

#[test]
fn status_rail_aligns_both_sides_and_keeps_the_tint_off_code() {
    use crate::style::Tokens;
    use ratatui::style::Modifier;
    use strop_core::theme::ThemeId;

    let (_root, mut editor) = expanded_status("line revised\nextra\n");
    for id in ThemeId::ALL {
        editor.set_theme(id);
        let t = Tokens::new(id);
        let grid = frame(&mut editor, &mut settle_analysis(), (100, 24));
        assert_eq!(cells(&grid, 3, 14), "▌ M src/lib.rs");
        assert_eq!(grid[(0, 3)].fg, crate::style::color(t.id.palette().accent));
        assert!(grid[(8, 3)].modifier.contains(Modifier::BOLD));
        assert!((0..99).all(|x| grid[(x, 3)].bg == t.preview));
        assert_eq!(cells(&grid, 4, 4), "│ @@");
        for (y, patch, tint, ink) in [
            (5, "│   1   1  line 1", t.surface, t.secondary),
            (6, "│   2     -line 2", t.diff_del_bg, t.text),
            (7, "│       2 +line revised", t.diff_add_bg, t.text),
            (8, "│       3 +extra", t.diff_add_bg, t.text),
            (9, "│   3   4  line 3", t.surface, t.secondary),
        ] {
            assert_eq!(cells(&grid, y, 99).trim_end(), patch);
            assert!((1..=10).all(|x| grid[(x, y)].bg == tint));
            assert!((11..99).all(|x| grid[(x, y)].bg == t.base));
            assert_eq!(grid[(11, y)].fg, ink);
            assert_eq!(
                editor.buf().line_text(usize::from(y)),
                patch.chars().skip(10).collect::<String>()
            );
        }
        // Even the changed substring stays on the base plane; weight
        // carries intra-line emphasis. The sign uses the rail's ink.
        assert!(grid[(16, 7)].modifier.contains(Modifier::BOLD));
        assert_eq!(grid[(10, 7)].fg, grid[(8, 7)].fg);
        assert_eq!(grid[(10, 6)].fg, grid[(4, 6)].fg);
        for y in [3, 5, 6, 7, 8, 9] {
            for x in 1..99 {
                let cell = &grid[(x, y)];
                if cell.symbol() != " " {
                    let ratio = crate::theme_tests::contrast(cell.fg, cell.bg);
                    assert!(ratio >= 4.5, "{} {x},{y}: {ratio}", id.name());
                }
            }
        }
    }
}

fn click(editor: &mut Editor, column: u16, row: u16) {
    use crate::editor::events::Request;
    use strop_core::frontend_input::{Input, Modifiers, MouseButton, MouseEvent, MouseKind};
    let left = MouseButton::Left;
    for kind in [MouseKind::Press(left), MouseKind::Release(left)] {
        editor.handle_app_event(Request::Input(Input::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: Modifiers::default(),
            clicks: 1,
        })));
    }
}

#[test]
fn status_rail_drops_numbers_before_signs_and_round_trips_pointer_and_caret() {
    let (_root, mut editor) = expanded_status("a界\tb\n");
    let start = editor.buf().line_start(7);
    for (columns, sign) in [(72, 10), (71, 2), (24, 2), (100, 10)] {
        let grid = frame(&mut editor, &mut settle_analysis(), (columns, 24));
        assert_eq!(grid[(sign, 7)].symbol(), "+");
        assert_eq!(grid[(sign, 6)].symbol(), "-");
        assert_eq!(grid[(sign + 2, 7)].symbol(), "界");
        assert_eq!(grid[(sign + 8, 7)].symbol(), "b");
        for (x, byte, caret) in [
            (sign + 3, 2, sign + 2),
            (sign + 8, 6, sign + 8),
            (1, 0, sign),
        ] {
            click(&mut editor, x, 7);
            assert_eq!(editor.head(), start + byte);
            let grid = frame(&mut editor, &mut settle_analysis(), (columns, 24));
            assert_eq!(
                strop_engine::editor::paint_view::active_caret(&editor),
                Some((caret, 7))
            );
            let t = crate::style::Tokens::new(editor.theme());
            assert_eq!(grid[(0, 7)].symbol(), "▌");
            assert_eq!(grid[(sign, 7)].bg, t.diff_add_bg);
            assert_eq!(
                grid[(0, 3)].bg,
                t.preview,
                "file stays selected in its hunk"
            );
        }
    }
}

#[test]
fn status_rail_keeps_the_last_code_cell_clear_of_the_scrollbar() {
    let (_root, mut editor) = expanded_status(&format!("{}end\n", "a".repeat(100)));
    for (columns, sign) in [(80, 10), (40, 2)] {
        keys(&mut editor, "8G0");
        frame(&mut editor, &mut settle_analysis(), (columns, 24));
        keys(&mut editor, "$");
        let grid = frame(&mut editor, &mut settle_analysis(), (columns, 24));
        assert!(editor.view().hscroll.get() > 0);
        assert_eq!(grid[(sign - 1, 7)].symbol(), "+");
        let last = columns - 2;
        assert_eq!(grid[(last, 7)].symbol(), "d");
        assert_eq!(
            strop_engine::editor::paint_view::active_caret(&editor),
            Some((last, 7))
        );
        let end = editor.head();
        click(&mut editor, last - 2, 7);
        assert_eq!(editor.head(), end - 2);
        click(&mut editor, sign - 1, 7);
        assert_eq!(editor.head(), editor.buf().line_start(7));
        let grid = frame(&mut editor, &mut settle_analysis(), (columns, 24));
        assert_eq!(grid[(sign, 7)].symbol(), "+");
    }
}

#[test]
fn status_rail_sizes_the_whole_hunk_to_the_largest_number() {
    let (_root, mut editor) = expanded_status(&"new\n".repeat(999));
    let grid = frame(&mut editor, &mut settle_analysis(), (74, 24));
    assert_eq!(cells(&grid, 5, 19), "│    1    1  line 1");
    assert_eq!(cells(&grid, 6, 19), "│    2      -line 2");
    keys(&mut editor, "G");
    let grid = frame(&mut editor, &mut settle_analysis(), (74, 24));
    assert!((0..23).any(|y| cells(&grid, y, 16) == "│      1000 +new"));
    let grid = frame(&mut editor, &mut settle_analysis(), (73, 24));
    assert!((0..23).any(|y| cells(&grid, y, 6) == "│ +new"));
}

/// #1056: a conflicted file tints both sides, labels the markers from
/// Git's resolved names, and opens `conflict 1 of 1` under `Space a`.
#[test]
fn conflict_buffer_and_actions() {
    let (root, _) = work_fixture();
    let file = root.path().join("src/lib.rs");
    git(root.path(), &["checkout", "-qb", "voided"]);
    std::fs::write(&file, "pub fn total() -> i64 {\n    2\n}\n").unwrap();
    git(root.path(), &["commit", "-qam", "voided"]);
    git(root.path(), &["checkout", "-q", "main"]);
    std::fs::write(&file, "pub fn total() -> i64 {\n    1\n}\n").unwrap();
    git(root.path(), &["commit", "-qam", "main"]);
    let merge = std::process::Command::new("git")
        .args(["merge", "--no-edit", "voided"])
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(!merge.status.success(), "expected merge conflict");

    let mut editor = crate::git_fixtures::editor_in(root.path(), "src/lib.rs");
    crate::git_fixtures::pump_hunks(&mut editor);
    let grid = frame(&mut editor, &mut settle_analysis(), (100, 30));
    let t = crate::style::Tokens::new(editor.theme());
    let start_y = (0u16..20)
        .find(|&y| cells(&grid, y, 45).contains("<<<<<<< HEAD"))
        .expect("conflict opener visible");
    let text_x = (0u16..20)
        .find(|&x| grid[(x, start_y)].symbol() == "<")
        .expect("conflict opener column");
    assert_eq!(grid[(0, start_y)].bg, t.base, "gutter keeps base ground");
    assert_eq!(
        grid[(text_x, start_y)].bg,
        t.pair,
        "ours marker wears ours ground"
    );
    assert_eq!(
        grid[(text_x, start_y + 1)].bg,
        t.pair,
        "ours body wears ours ground"
    );
    assert_eq!(
        grid[(text_x, start_y + 2)].bg,
        t.base,
        "separator stays on base"
    );
    assert_eq!(
        grid[(text_x, start_y + 3)].bg,
        t.diff_add_bg,
        "theirs body wears theirs ground"
    );
    assert_eq!(
        grid[(text_x, start_y + 4)].bg,
        t.diff_add_bg,
        "theirs marker wears theirs ground"
    );
    assert!(cells(&grid, start_y, 60).contains("ours: main"));
    assert!(cells(&grid, start_y + 4, 60).contains("theirs"));

    editor.feed_text(&format!("{}G a", start_y + 1));
    editor.wait_picker();
    let actions = frame(&mut editor, &mut settle_analysis(), (100, 30));
    assert_golden("conflict-actions-copper-100x30", &actions);
}

/// #1057: `Space g p` opens an A5 under-line card matching `hunk-1` (100×30),
/// keeping its line visible and preserving contrast on every palette.
#[test]
fn hunk_card_under_line() {
    use crate::style::Tokens;
    use strop_core::theme::ThemeId;

    let (root, _) = work_fixture();
    let ledger = root.path().join("src/ledger.rs");
    let base = concat!(
        "use std::collections::BTreeMap;\n\n",
        "/// One dated line of the ledger. Amounts are whole cents.\n",
        "#[derive(Debug, Clone, PartialEq, Eq)]\n",
        "pub struct Entry {\n",
        "    pub date: String,\n",
        "    pub account: String,\n",
        "    pub cents: i64,\n",
        "}\n\n",
        "#[derive(Debug, Default)]\n",
        "pub struct Ledger {\n",
        "    entries: Vec<Entry>,\n",
        "}\n\n",
        "impl Ledger {\n",
        "    pub fn push(&mut self, entry: Entry) {\n",
        "        self.entries.push(entry);\n",
        "    }\n\n",
        "    pub fn entries(&self) -> &[Entry] {\n",
        "        &self.entries\n",
        "    }\n\n",
        "    /// The sum of every entry.\n",
        "    pub fn total_cents(&self) -> i64 {\n",
        "        self.entries.iter().map(|entry| entry.cents).sum()\n",
        "    }\n\n",
        "    /// The sum per account, in account order.\n",
        "    pub fn by_account(&self) -> BTreeMap<&str, i64> {\n",
        "        let mut totals = BTreeMap::new();\n",
        "        for entry in &self.entries {\n",
        "            *totals.entry(entry.account.as_str()).or_insert(0) += entry.cents;\n",
        "        }\n",
        "        totals\n",
        "    }\n",
        "}\n",
    );
    let edited = base
        .replace(
            "        self.entries.push(entry);\n",
            "        debug_assert!(entry.cents != 0);\n        self.entries.push(entry);\n",
        )
        .replace(
            "    /// The sum of every entry.\n",
            "    pub fn is_empty(&self) -> bool {\n        self.entries.is_empty()\n    }\n\n    /// The sum of every entry, in cents.\n",
        )
        .replace(
            "        totals\n    }\n}\n",
            "        totals\n    }\n\n    pub fn len(&self) -> usize {\n        self.entries.len()\n    }\n}\n",
        );
    std::fs::write(&ledger, base).unwrap();
    git(root.path(), &["add", "src/ledger.rs"]);
    git(root.path(), &["commit", "-qm", "ledger"]);
    std::fs::write(&ledger, edited).unwrap();

    let mut editor = crate::git_fixtures::editor_in(root.path(), "src/ledger.rs");
    crate::git_fixtures::pump_hunks(&mut editor);
    editor.feed_text("14Gzt18G0 gp");
    assert!(editor.hunk_card().is_some());

    let grid = frame(&mut editor, &mut settle_analysis(), (100, 30));
    assert!(cells(&grid, 4, 60).contains("debug_assert!(entry.cents != 0);"));
    assert!(cells(&grid, 5, 99).contains("unstaged · hunk 1 of 3"));
    assert!(cells(&grid, 5, 99).trim_end().ends_with("+1 ──"));
    assert!(cells(&grid, 7, 60).contains("+        debug_assert!(entry.cents != 0);"));
    assert!(cells(&grid, 9, 99).contains("────"));
    assert!(cells(&grid, 10, 99).contains("s stage   X discard   ]c/[c next/prev   esc close"));
    assert!(cells(&grid, 29, 20).contains("NORMAL"));
    assert_golden("hunk-card-copper-100x30", &grid);

    for id in ThemeId::ALL {
        editor.set_theme(id);
        let t = Tokens::new(id);
        let grid = frame(&mut editor, &mut settle_analysis(), (100, 30));
        assert_eq!(grid[(6, 7)].bg, t.diff_add_bg);
        for y in 5..=9 {
            for x in 6..99 {
                let cell = &grid[(x, y)];
                if cell.symbol() != " " && cell.symbol() != "─" {
                    let ratio = crate::theme_tests::contrast(cell.fg, cell.bg);
                    assert!(ratio >= 4.5, "{} {x},{y}: {ratio}", id.name());
                }
            }
        }
    }
}

/// #1057: a hunk taller than the under-line budget clips cleanly and adds
/// `enter full view` plus the omitted display row count on the footer.
#[test]
fn hunk_card_long_truncates_with_full_view_hint() {
    let (root, _) = work_fixture();
    let path = root.path().join("src/lib.rs");
    let before = std::fs::read_to_string(&path).unwrap();
    let extra: String = (1..=20).map(|n| format!("added line {n}\n")).collect();
    std::fs::write(&path, before.replace("line 2\n", &extra)).unwrap();
    let mut editor = crate::git_fixtures::editor_in(root.path(), "src/lib.rs");
    crate::git_fixtures::pump_hunks(&mut editor);
    editor.feed_text("2G gp");
    assert!(editor.hunk_card().is_some());

    let grid = frame(&mut editor, &mut settle_analysis(), (100, 30));
    let text = crate::grid_text(&grid, 30);
    assert!(text.contains("unstaged · hunk 1 of 1"), "{text}");
    assert!(text.contains("+20 -1 ──"), "{text}");
    assert!(text.contains("enter full view"), "{text}");
    assert!(text.contains("more rows"), "{text}");
    assert!(cells(&grid, 1, 40).contains("added line 1"));
    assert_golden("hunk-card-long-copper-100x30", &grid);
}
