//! Pane chrome (0103, plans/0104 §6): each pane's title rule and the
//! dividers between side-by-side panes, with the junctions where they meet.
//! Paint reads the prepared panes and dividers only (AR03): it never places
//! a window itself.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::Frame;

use strop_core::id::DocumentId;
use strop_engine::editor::prepare::PreparedView;

use std::fmt::Write as _;

use super::paint::{RowPainter, Scratch};
use crate::editor::Editor;
use crate::style::Tokens;

/// The pane's identity in its top border: number, workspace-relative
/// name, dirty `●` (warning) and `[RO]`. `Document::label` is the shared
/// document-aware projection — local paths workspace-relative, outside
/// paths absolute, remote resources keeping their authority;
/// never the active-document modeline projection for an inactive pane.
#[expect(
    clippy::too_many_arguments,
    reason = "one title rule takes the editor, the style table, the scratch, the frame and the pane's identity; they are not one thing to group"
)]
pub(super) fn render_title_rule(
    editor: &Editor,
    t: &Tokens,
    scratch: &mut Scratch,
    frame: &mut Frame,
    rect: Rect,
    index: usize,
    doc: DocumentId,
    active: bool,
) {
    let document = editor.doc(doc);
    let root = document
        .buf
        .path
        .as_deref()
        .and_then(|path| editor.workspace_root_path(&strop_workspace::Filesystem::Local, path))
        .unwrap_or(editor.cwd());
    let name = document.label(root);
    let w = usize::from(rect.width);
    // A terminal buffer is read-only by nature, not by flag: `[RO]` would
    // say nothing (0090 §4).
    let is_terminal = matches!(
        document.source,
        strop_engine::editor::DocumentSource::Terminal(_)
    );
    let readonly = document.buf.readonly && !is_terminal;
    // `─ N ` + name + flags + ` ──`: the flags and the rule are reserved
    // before the name clips, so focus, dirty and read-only survive narrow.
    const DIRTY: &str = " ●";
    const READONLY: &str = " [RO]";
    let dirty = document.buf.is_dirty();
    let flags = if dirty { cells(DIRTY) } else { 0 } + if readonly { cells(READONLY) } else { 0 };
    let number = index + 1;
    // `N ` in cells: its digits and the space
    let number_cells = number
        .checked_ilog10()
        .map_or(1, |digits| digits as usize + 1)
        + 1;
    let fixed = 2 + number_cells + flags;
    let outside_workspace = document
        .buf
        .path
        .as_deref()
        .is_some_and(|path| path.is_absolute() && path.strip_prefix(root).is_err());
    let retain_authority = outside_workspace || document.remote_metadata().is_some() || is_terminal;
    // The title is the pane's heading (0088 §2 "File names"): authority
    // muted, directory secondary, name bold. An inactive pane is all
    // muted, the name still bold; a terminal's `term://` identity is one
    // name, clipped from its end.
    let label = if is_terminal {
        crate::file_name::Label::local(name.as_ref())
    } else {
        crate::file_name::Label::parse(&name)
    };
    // the trailing ` ──` is reserved only while the whole name fits; a
    // tight pane spends every cell on identity instead
    let closes = fixed + label.width() + 3 <= w;
    let budget = w.saturating_sub(fixed + if closes { 3 } else { 0 });
    let label = if is_terminal {
        crate::file_name::Label::local(crate::clip::clip_end(&label.path, budget))
    } else if retain_authority {
        label.clipped(budget)
    } else {
        crate::file_name::Label::local(crate::clip::path_suffix(&label.path, budget))
    };
    let (dir, leaf) = if is_terminal {
        ("", label.path.as_ref())
    } else {
        crate::file_name::split(&label.path)
    };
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
        run(scratch, format_args!("─ "), border);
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
        let warning = Style::default().fg(t.warning);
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
        RowPainter::new(grid, row, 0).fixed(scratch, w, document.indent.tab.max(1));
    };
}

/// A static flag's cells.
fn cells(text: &str) -> usize {
    crate::clip::width(text)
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
pub(super) fn render_dividers(t: &Tokens, frame: &mut Frame, area: Rect, prepared: &PreparedView) {
    let modeline = area.y + area.height.saturating_sub(1);
    let titled = || {
        prepared
            .panes
            .iter()
            .map(|pane| pane.rect)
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
