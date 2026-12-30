//! Pane chrome (0103, plans/0104 §6): each pane's title rule and the
//! dividers between side-by-side panes, with the junctions where they meet.
//! Paint reads the prepared panes and dividers only (AR03): it never places
//! a window itself.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::Frame;

use strop_engine::view::{FolderHead, PaneLayout, PaneTitle, ShellHead};

use std::fmt::Write as _;

use super::paint::{RowPainter, Scratch};
use crate::style::{AccentRole, Tokens};

/// The pane's identity in its top border: number, workspace-relative
/// name, dirty `●` (warning) and `[RO]`. `Document::label` is the shared
/// document-aware projection — local paths workspace-relative, outside
/// paths absolute, remote resources keeping their authority;
/// never the active-document modeline projection for an inactive pane.
pub(super) fn render_title_rule(
    t: &Tokens,
    scratch: &mut Scratch,
    frame: &mut Frame,
    rect: Rect,
    index: usize,
    title: &PaneTitle<'_>,
    active: bool,
) {
    if let Some(shell) = title.shell_head.as_ref() {
        let row = Rect {
            y: rect.y.saturating_sub(1),
            height: 1,
            width: rect.width,
            x: rect.x,
        };
        render_shell_bar(t, scratch, frame, row, Some(index + 1), shell, active);
        return;
    }
    let name = title.name.as_ref();
    let w = usize::from(rect.width);
    let readonly = title.readonly;
    // `▌ N ` (active) or `─ N ` (inactive) + name + flags + ` ──`: the flags
    // and the rule are reserved before the name clips, so focus, dirty and
    // read-only survive narrow.
    const DIRTY: &str = " ●";
    const READONLY: &str = " [RO]";
    let dirty = title.dirty;
    let flags = if dirty { cells(DIRTY) } else { 0 } + if readonly { cells(READONLY) } else { 0 };
    let number = index + 1;
    // `N ` in cells: its digits and the space
    let number_cells = number
        .checked_ilog10()
        .map_or(1, |digits| digits as usize + 1)
        + 1;
    let fixed = 2 + number_cells + flags;
    let retain_authority = title.retain_authority;
    // The title is the pane's heading (0088 §2 "File names"): authority
    // muted, directory secondary, name bold. An inactive pane is all
    // muted, the name still bold.
    let label = crate::file_name::Label::parse(name);
    // the trailing ` ──` is reserved only while the whole name fits; a
    // tight pane spends every cell on identity instead
    let closes = fixed + label.width() + 3 <= w;
    let budget = w.saturating_sub(fixed + if closes { 3 } else { 0 });
    let label = if retain_authority {
        label.clipped(budget)
    } else {
        crate::file_name::Label::local(strop_engine::view::clip::path_suffix(&label.path, budget))
    };
    let (dir, leaf) = crate::file_name::split(&label.path);
    let border = Style::default().fg(if active { t.muted } else { t.faint });
    let ink = Style::default().fg(if active { t.text } else { t.muted });
    let (dir_ink, leaf_ink) = if active {
        (
            crate::file_name::dir_style(t),
            crate::file_name::name_style(crate::file_name::Role::Heading, t),
        )
    } else {
        (ink, ink.add_modifier(Modifier::BOLD))
    };
    let row = Rect {
        y: rect.y.saturating_sub(1),
        height: 1,
        width: rect.width,
        x: rect.x,
    };
    let grid = frame.buffer_mut();
    grid.set_style(row, Style::default().bg(t.base));
    {
        // the title's runs, and the cells they take as spans would
        let mut used = 0;
        let mut run = |scratch: &mut Scratch, text: std::fmt::Arguments<'_>, style: Style| {
            let start = scratch.text.len();
            // writing into a String cannot fail
            scratch.text.write_fmt(text).unwrap_or_default();
            used += Span::raw(&scratch.text[start..]).width();
            scratch.runs.push((scratch.text.len(), style));
        };
        scratch.clear();
        if active {
            run(
                scratch,
                format_args!("▌"),
                t.here(AccentRole::ActivePaneBar),
            );
            run(scratch, format_args!(" "), border);
        } else {
            run(scratch, format_args!("─ "), border);
        }
        run(scratch, format_args!("{number} "), ink);
        if let Some(authority) = &label.authority {
            let style = if active {
                crate::file_name::authority_style(t)
            } else {
                ink
            };
            run(scratch, format_args!("{authority} "), style);
        }
        run(scratch, format_args!("{dir}"), dir_ink);
        run(scratch, format_args!("{leaf}"), leaf_ink);
        let warning = Style::default().fg(t.diag.warning);
        if dirty {
            run(scratch, format_args!("{DIRTY}"), warning);
        }
        if readonly {
            run(scratch, format_args!("{READONLY}"), warning);
        }
        if closes && used < w {
            scratch.text.push(' ');
            for _ in 1..w - used {
                scratch.text.push('─');
            }
            scratch.runs.push((scratch.text.len(), border));
        }
        RowPainter::new(grid, row, 0).fixed(scratch, w, title.tab.max(1));
    };
}

/// A folder pane's non-editable head line: folder name and item count,
/// drawn as chrome on the pane's top row (never part of the buffer).
pub(super) fn render_folder_head(
    t: &Tokens,
    scratch: &mut Scratch,
    frame: &mut Frame,
    rect: Rect,
    head: &FolderHead,
) {
    let w = usize::from(rect.width);
    if w == 0 || rect.height == 0 {
        return;
    }
    let row = Rect { height: 1, ..rect };
    let grid = frame.buffer_mut();
    grid.set_style(row, Style::default().bg(t.base));
    let base = Style::default().bg(t.base);
    let name_style = Style::default()
        .fg(t.text)
        .bg(t.base)
        .add_modifier(Modifier::BOLD);
    let summary_style = Style::default().fg(t.muted).bg(t.base);
    scratch.clear();
    scratch.text.push_str("  ");
    scratch.runs.push((scratch.text.len(), base));
    scratch.text.push_str(&head.name);
    scratch.runs.push((scratch.text.len(), name_style));
    scratch.text.push_str("  ");
    scratch.runs.push((scratch.text.len(), base));
    scratch.text.push_str(&head.summary);
    scratch.runs.push((scratch.text.len(), summary_style));
    RowPainter::new(grid, row, 0).fixed(scratch, w, 1);
}

/// A single-pane `[Shell Output]` chrome header rule: `[Shell Output] <cmd>`
/// with right-aligned color-coded exit badge and elapsed time (#1193).
pub(super) fn render_shell_head(
    t: &Tokens,
    scratch: &mut Scratch,
    frame: &mut Frame,
    rect: Rect,
    head: &ShellHead,
    active: bool,
) {
    if rect.width == 0 || rect.height == 0 {
        return;
    }
    render_shell_bar(
        t,
        scratch,
        frame,
        Rect { height: 1, ..rect },
        None,
        head,
        active,
    );
}

/// A header bar's runs as they are laid, counting its cells.
struct Bar<'s> {
    scratch: &'s mut Scratch,
    used: usize,
}

impl Bar<'_> {
    fn push(&mut self, text: &str, style: Style) {
        self.scratch.text.push_str(text);
        self.used += cells(text);
        self.scratch.runs.push((self.scratch.text.len(), style));
    }

    /// Draw the rule to the last of `width` cells.
    fn rule_to(&mut self, width: usize, style: Style) {
        let rest = width.saturating_sub(self.used);
        if rest > 0 {
            self.push(&"─".repeat(rest), style);
        }
    }
}

/// ` exit N · 1.2s `; quick commands show no time.
fn exit_badge(head: &ShellHead) -> String {
    let status = match (head.failed, head.exit_code) {
        (false, Some(0) | None) => "exit 0".to_owned(),
        (_, Some(code)) => format!("exit {code}"),
        (true, None) => "failed".to_owned(),
    };
    if head.elapsed_ms < 100 {
        return format!(" {status} ");
    }
    let elapsed = strop_engine::view::rows::shell::format_elapsed(head.elapsed_ms);
    format!(" {status} · {elapsed} ")
}

/// The pane's mark and number, or a plain rule.
fn bar_lead(bar: &mut Bar<'_>, t: &Tokens, number: Option<usize>, border: Style, active: bool) {
    let Some(number) = number else {
        bar.push("── ", border);
        return;
    };
    if active {
        bar.push("▌", t.here(AccentRole::ActivePaneBar));
        bar.push(" ", border);
    } else {
        bar.push("─ ", border);
    }
    bar.push(
        &format!("{number} "),
        Style::default().fg(if active { t.text } else { t.muted }),
    );
}

fn render_shell_bar(
    t: &Tokens,
    scratch: &mut Scratch,
    frame: &mut Frame,
    row: Rect,
    number: Option<usize>,
    head: &ShellHead,
    active: bool,
) {
    let w = usize::from(row.width);
    if w == 0 {
        return;
    }
    let grid = frame.buffer_mut();
    grid.set_style(row, Style::default().bg(t.base));
    let border = Style::default().fg(if active { t.muted } else { t.faint });
    let title_ink = Style::default()
        .fg(if active { t.text } else { t.muted })
        .add_modifier(Modifier::BOLD);
    let cmd_ink = Style::default().fg(if active { t.secondary } else { t.muted });
    let badge = exit_badge(head);
    let badge_ink = Style::default()
        .fg(if head.failed {
            t.diag.error
        } else {
            t.diff.add
        })
        .add_modifier(Modifier::BOLD);
    let badge_w = cells(&badge);
    scratch.clear();
    let mut bar = Bar { scratch, used: 0 };
    bar_lead(&mut bar, t, number, border, active);
    bar.push("[Shell Output]", title_ink);
    let show_badge = w >= bar.used.saturating_add(badge_w).saturating_add(6);
    let tail_reserve = if show_badge { badge_w + 5 } else { 0 };
    let cmd_room = w
        .saturating_sub(bar.used)
        .saturating_sub(tail_reserve)
        .saturating_sub(2);
    if cmd_room >= 3 && !head.command.is_empty() {
        let cmd = strop_engine::view::clip::clip_end(&head.command, cmd_room);
        bar.push(" ", border);
        bar.push(&cmd, cmd_ink);
    }
    if show_badge && bar.used + badge_w + 4 < w {
        bar.push(" ", border);
        let fill = w
            .saturating_sub(bar.used)
            .saturating_sub(badge_w)
            .saturating_sub(4);
        if fill > 0 {
            bar.push(&"─".repeat(fill), border);
        }
        bar.push(&badge, badge_ink);
        bar.rule_to(w, border);
    } else if bar.used + 2 <= w {
        bar.push(" ", border);
        bar.rule_to(w, border);
    }
    RowPainter::new(grid, row, 0).fixed(bar.scratch, w, 1);
}

/// A static flag's cells.
fn cells(text: &str) -> usize {
    strop_engine::view::clip::width(text)
}

/// The divider glyph at one cell (plans/0104 §6 rule 3): whether a title
/// rule ends against it on the `left`, starts after it on the `right`, and
/// whether the divider continues from `up`.
pub(super) fn junction(left: bool, right: bool, up: bool) -> &'static str {
    match (left, right, up) {
        (false, false, _) => "│",
        (_, _, false) => "┬",
        (true, true, true) => "┼",
        (false, true, true) => "├",
        (true, false, true) => "┤",
    }
}

/// Every divider, `fg.faint` (it belongs to neither pane), with its
/// junctions; then `┴` where a divider ends on a title rule below it — on a
/// rule cell only, a name is never overwritten, in the title's own ink.
pub(super) fn render_dividers(t: &Tokens, frame: &mut Frame, area: Rect, prepared: &PaneLayout) {
    let modeline = area.y + area.height.saturating_sub(1);
    let titled = || {
        prepared
            .panes
            .iter()
            .copied()
            .filter(|rect| prepared.panes.len() > 1 && rect.width > 0 && rect.height > 0)
    };
    let in_divider = |x: u16, y: u16| {
        prepared
            .dividers
            .iter()
            .any(|d| d.x == x && (d.y..d.y + d.height).contains(&y))
    };
    for divider in &prepared.dividers {
        let x = divider.x;
        for y in divider.y..(divider.y + divider.height).min(modeline) {
            let left = titled().any(|r| r.y.checked_sub(1) == Some(y) && r.x + r.width == x);
            let right = titled().any(|r| r.y.checked_sub(1) == Some(y) && r.x == x + 1);
            let up = y > divider.y
                || prepared
                    .dividers
                    .iter()
                    .any(|other| other.x == x && other.y + other.height == y);
            let cell = &mut frame.buffer_mut()[(x, y)];
            cell.set_symbol(junction(left, right, up));
            cell.set_fg(t.faint);
            cell.set_bg(t.base);
        }
        let below = divider.y + divider.height;
        if below < modeline && !in_divider(x, below) {
            let cell = &mut frame.buffer_mut()[(x, below)];
            if cell.symbol() == "─" {
                cell.set_symbol("┴");
            }
        }
    }
}

#[cfg(test)]
mod value_tests {
    //! The chrome painted from hand-built values: no `Editor`.
    use ratatui::backend::TestBackend;
    use ratatui::layout::Rect;
    use ratatui::Terminal;
    use strop_engine::view::{CellRect, PaneLayout, PaneTitle};

    use super::*;
    use crate::tokens;

    fn title(name: &str, dirty: bool) -> PaneTitle<'_> {
        PaneTitle {
            name: name.into(),
            retain_authority: false,
            dirty,
            readonly: false,
            tab: 4,
            shell_head: None,
        }
    }

    fn row(terminal: &Terminal<TestBackend>, y: u16, width: u16) -> String {
        let grid = terminal.backend().buffer();
        (0..width).map(|x| grid[(x, y)].symbol()).collect()
    }

    #[test]
    fn title_rule_shows_active_bar_number_name_and_dirty_flag() {
        let mut terminal = Terminal::new(TestBackend::new(30, 4)).unwrap();
        let mut scratch = Scratch::default();
        let t = tokens();
        terminal
            .draw(|frame| {
                render_title_rule(
                    &t,
                    &mut scratch,
                    frame,
                    Rect::new(0, 1, 30, 3),
                    1,
                    &title("src/main.rs", true),
                    true,
                );
            })
            .unwrap();
        let line = row(&terminal, 0, 30);
        assert!(line.starts_with("▌ 2 src/main.rs ●"), "{line:?}");
        let grid = terminal.backend().buffer();
        let accent = t.here(AccentRole::ActivePaneBar).fg.unwrap();
        assert_eq!(grid[(0, 0)].symbol(), "▌");
        assert_eq!(grid[(0, 0)].fg, accent);
        assert_ne!(grid[(1, 0)].fg, accent);
        assert_ne!(grid[(2, 0)].fg, accent);
        assert_eq!(grid[(29, 0)].symbol(), "─");
        assert_eq!(grid[(29, 0)].fg, t.muted);
    }

    #[test]
    fn inactive_title_rule_leads_with_faint_rule_not_bar() {
        let mut terminal = Terminal::new(TestBackend::new(30, 4)).unwrap();
        let mut scratch = Scratch::default();
        let t = tokens();
        terminal
            .draw(|frame| {
                render_title_rule(
                    &t,
                    &mut scratch,
                    frame,
                    Rect::new(0, 1, 30, 3),
                    1,
                    &title("src/main.rs", true),
                    false,
                );
            })
            .unwrap();
        let line = row(&terminal, 0, 30);
        assert!(line.starts_with("─ 2 src/main.rs ●"), "{line:?}");
        assert!(!line.contains('▌'), "{line:?}");
        let grid = terminal.backend().buffer();
        assert_eq!(grid[(0, 0)].fg, t.faint);
        assert_eq!(grid[(29, 0)].fg, t.faint);
    }

    #[test]
    fn divider_gets_a_junction_where_a_title_rule_meets_it() {
        let layout = PaneLayout {
            active: 0,
            panes: vec![CellRect::new(0, 1, 9, 3), CellRect::new(10, 1, 9, 3)],
            dividers: vec![CellRect::new(9, 0, 1, 4)],
        };
        let mut terminal = Terminal::new(TestBackend::new(19, 5)).unwrap();
        terminal
            .draw(|frame| render_dividers(&tokens(), frame, frame.area(), &layout))
            .unwrap();
        assert_eq!(row(&terminal, 1, 19).chars().nth(9), Some('│'));
    }

    #[test]
    fn shell_head_renders_command_and_color_coded_exit_badges() {
        let t = tokens();
        let mut scratch = Scratch::default();
        for (head, expect_text, expect_fg) in [
            (
                ShellHead {
                    command: "cargo test".into(),
                    exit_code: Some(0),
                    failed: false,
                    elapsed_ms: 140,
                },
                "exit 0 · 0.14s",
                t.diff.add,
            ),
            (
                ShellHead {
                    command: "cargo test --quiet".into(),
                    exit_code: Some(101),
                    failed: true,
                    elapsed_ms: 420,
                },
                "exit 101 · 0.42s",
                t.diag.error,
            ),
        ] {
            let mut terminal = Terminal::new(TestBackend::new(80, 3)).unwrap();
            terminal
                .draw(|frame| {
                    render_shell_head(&t, &mut scratch, frame, Rect::new(0, 0, 80, 3), &head, true);
                })
                .unwrap();
            let line = row(&terminal, 0, 80);
            assert!(line.contains("[Shell Output]"), "{line:?}");
            assert!(line.contains(&head.command), "{line:?}");
            let badge_byte = line.find(expect_text).expect(&line);
            let badge_x = line[..badge_byte].chars().count() as u16;
            let cell = &terminal.backend().buffer()[(badge_x, 0)];
            assert_eq!(cell.fg, expect_fg);
            assert!(cell.modifier.contains(Modifier::BOLD));
        }
    }
}
