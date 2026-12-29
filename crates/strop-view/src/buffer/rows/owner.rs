//! Who owns a pane's row (0100 §6.1). A buffer is exactly one of a file,
//! the help buffer, a directory listing, the review buffer, a collection
//! or a git surface — what its source is decides, not the order of a
//! chain of checks. The owner is computed as data, then painted into one
//! `Painted` row the pane composes overlays over.

use ratatui::style::{Modifier, Style};

use super::{collection, commit_message, directory, PaneView};
use crate::block::gutter;
use crate::block::Painted;
use crate::diff;
use crate::style::Tokens;
use strop_engine::view::geometry::Gutter;
use strop_engine::view::help::HelpPage;
use strop_engine::view::rows::collection::CollectionRowInfo;
use strop_engine::view::rows::directory::DirectoryRows;
use strop_engine::view::rows::review::ReviewRow;
use strop_engine::view::rows::status::StatusView;
use strop_engine::view::surface::SurfaceView;

/// A block surface's row (0100 §3.1): drawn by its surface's adapter.
pub(super) enum Block<'a> {
    Collection(&'a CollectionRowInfo),
    Diff(SurfaceView<'a>),
    Status(&'a StatusView),
    /// The commit log and a commit's files.
    List(SurfaceView<'a>),
}

pub(super) enum Owner<'a> {
    /// A file's line: sign, line number, the cursor line. A commit
    /// message adds its three inks (0100 §4.6); a `[Shell Output]` buffer
    /// highlights navigable `path:line[:col]` links in `syn.link` (#1193).
    File {
        commit_message: bool,
        shell_output: bool,
    },
    /// The help buffer's typed lines (render/help.rs).
    Help(&'a HelpPage),
    /// A directory listing's row.
    Directory(&'a dyn DirectoryRows),
    /// A row of the review buffer (0094).
    Review(&'a ReviewRow),
    Block(Block<'a>),
}

/// What a pane is, read once per frame.
pub(super) struct Pane<'a> {
    pub gutter: Gutter,
    pub surface: Option<SurfaceView<'a>>,
    pub directory: Option<&'a dyn DirectoryRows>,
    pub help: Option<&'a HelpPage>,
    pub commit_message: bool,
    pub shell_output: bool,
}

impl<'a> Pane<'a> {
    /// The owner of line `line`; `info` is the collection's row facts.
    pub(super) fn owner(
        &self,
        view: &PaneView<'a>,
        line: usize,
        info: Option<&'a CollectionRowInfo>,
    ) -> Owner<'a> {
        if let Some(page) = self.help {
            return Owner::Help(page);
        }
        let file = Owner::File {
            commit_message: self.commit_message,
            shell_output: self.shell_output,
        };
        match (self.gutter, self.surface) {
            (Gutter::Source, _) => info.map_or(file, |info| Owner::Block(Block::Collection(info))),
            (Gutter::Pair, Some(surface)) => Owner::Block(Block::Diff(surface)),
            (Gutter::List, Some(SurfaceView::Status { view })) => Owner::Block(Block::Status(view)),
            (Gutter::List, Some(surface)) => Owner::Block(Block::List(surface)),
            (Gutter::Pair | Gutter::List, None) => file,
            (Gutter::Review | Gutter::Lines, _) => match self.directory {
                Some(directory) => Owner::Directory(directory),
                None => view
                    .body
                    .rows
                    .review_row(view.doc, line)
                    .map_or(file, Owner::Review),
            },
        }
    }
}

/// One row's inputs.
pub(super) struct Row<'t> {
    pub line: usize,
    pub text: ropey::RopeSlice<'t>,
    /// The pane's cursor is on this row and the pane shows overlays.
    pub cursor: bool,
    /// The line the pane's cursor is on.
    pub cursor_line: usize,
}

/// The widths a row is laid out in: the number gutter, the text column
/// and a list surface's layout.
#[derive(Clone, Copy)]
pub(super) struct Cells {
    pub gutter: usize,
    pub text: usize,
    pub list: diff::ListLayout,
}

impl<'a> Owner<'a> {
    pub(super) fn paint(
        &self,
        t: &Tokens,
        view: &PaneView,
        row: &Row<'_>,
        cells: Cells,
    ) -> Painted<'a> {
        let line = row.line;
        match self {
            Owner::Block(Block::Collection(info)) => collection::painted(
                t,
                view,
                info,
                line,
                row.text,
                sign(t, view, line),
                (cells.gutter, cells.text),
            ),
            Owner::Block(Block::Diff(surface)) => {
                diff::painted(t, *surface, line, row.cursor, cells.gutter, cells.text)
                    .unwrap_or_default()
            }
            Owner::Block(Block::Status(status)) => diff::status_painted(
                t,
                status,
                line,
                row.text,
                (row.cursor_line, view.overlays),
                view.hscroll.get() != 0,
                cells.text,
            )
            .unwrap_or_else(|| list_blank(t, row.cursor)),
            Owner::Block(Block::List(surface)) => diff::list_painted(
                t,
                *surface,
                line,
                (row.cursor, row.cursor_line),
                cells.list,
                cells.text,
            )
            .unwrap_or_else(|| list_blank(t, row.cursor)),
            Owner::Directory(directory) => {
                let now = view.now;
                let mut painted = directory::row(t, *directory, now, line, row.text, row.cursor)
                    .unwrap_or_default();
                painted.gutter = numbered(t, view, row, cells.gutter);
                painted
            }
            Owner::Help(page) => {
                // the section the pane's cursor is in wears the chip
                let buf = view.body.buffer;
                let column = view.cursor.saturating_sub(buf.line_start(row.cursor_line));
                Painted {
                    gutter: gutter::list(t, gutter::Sign::Blank),
                    text: crate::help::line_spans(
                        t,
                        page,
                        line,
                        &row.text.to_string(),
                        cells.text,
                        page.tab_at(row.cursor_line, column),
                    ),
                    ..Default::default()
                }
            }
            Owner::Review(review) => {
                let mut painted = super::review::painted(t, review, view, row, cells.text);
                if view.body.gutter == Gutter::Lines {
                    painted.gutter = numbered(t, view, row, cells.gutter);
                }
                painted
            }
            Owner::File {
                commit_message,
                shell_output,
            } => {
                let text = if *commit_message {
                    commit_message::spans(t, line, &row.text.to_string()).unwrap_or_default()
                } else if *shell_output {
                    shell_link_spans(t, &row.text.to_string())
                } else {
                    Vec::new()
                };
                let mut painted = Painted {
                    gutter: numbered(t, view, row, cells.gutter),
                    text,
                    // the cursor line is painted in file buffers (0088 rule 1);
                    // selection, search and flash still override per cell
                    row_bg: row.cursor.then_some(t.cursorline),
                    ..Default::default()
                };
                if let Some(conflict) = view.body.conflict_row(line) {
                    super::conflict::apply(t, conflict, row, &mut painted);
                }
                painted
            }
        }
    }

    /// The band under a directory row or the cursor line covers the
    /// gutter too, so the row reads as one surface; help keeps its own.
    pub(super) fn band_covers_gutter(&self, cursor: bool) -> bool {
        match self {
            Owner::Directory(_) => true,
            Owner::Help(_) => false,
            Owner::File { .. } | Owner::Review(_) | Owner::Block(_) => cursor,
        }
    }
}

/// Highlight navigable `path:line[:col]` spans inside `[Shell Output]` rows (#1193).
fn shell_link_spans(t: &Tokens, text: &str) -> Vec<ratatui::text::Span<'static>> {
    let links = strop_engine::view::rows::shell::link_spans(text);
    if links.is_empty() {
        return Vec::new();
    }
    let plain = Style::default().fg(t.text);
    let link = Style::default()
        .fg(t.syn.link)
        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    let mut out = Vec::with_capacity(links.len() * 2 + 1);
    let mut cursor = 0usize;
    for span in links {
        if span.start > cursor {
            out.push(ratatui::text::Span::styled(
                text[cursor..span.start].to_owned(),
                plain,
            ));
        }
        out.push(ratatui::text::Span::styled(
            text[span.start..span.end].to_owned(),
            link,
        ));
        cursor = span.end;
    }
    if cursor < text.len() {
        out.push(ratatui::text::Span::styled(
            text[cursor..].to_owned(),
            plain,
        ));
    }
    out
}

/// A list surface's row with nothing to draw (the loading row).
fn list_blank(t: &Tokens, cursor: bool) -> Painted<'static> {
    Painted {
        gutter: gutter::list(
            t,
            if cursor {
                gutter::Sign::Cursor
            } else {
                gutter::Sign::Blank
            },
        ),
        row_bg: cursor.then_some(t.cursorline),
        ..Default::default()
    }
}

/// The lines gutter: the sign column, then the line number.
fn numbered(t: &Tokens, view: &PaneView, row: &Row<'_>, width: usize) -> gutter::Cells {
    let line = row.line;
    // the lines a range being typed names wear bold text (0110 §3.2)
    let named = view.overlays
        && view
            .body
            .rows
            .named_lines()
            .is_some_and(|(first, last)| (first..=last).contains(&line));
    let cursor = row.cursor_line == line;
    gutter::numbered(t, sign(t, view, line), Some(line + 1), cursor, named, width)
}

/// The sign column: diagnostics win over git signs (merged gutter,
/// 0009), and only the pane's own buffer shows them.
fn sign(t: &Tokens, view: &PaneView, line_idx: usize) -> gutter::Mark {
    let painted = |symbol, style: Style| gutter::Mark {
        symbol,
        style: style.add_modifier(Modifier::BOLD),
    };
    let mark = |symbol, color| painted(symbol, Style::default().fg(color));
    if let Some(directory) = view.body.directory {
        if directory.failed(line_idx) {
            return mark("!", t.diff_del);
        }
        if view.overlays && view.body.buffer.line_of(view.cursor) == line_idx {
            return painted("▌", t.here(crate::style::AccentRole::SelectedRowBar));
        }
    }
    if let Some(sev) = view.marks.severity(view.doc, line_idx + 1) {
        // severity dot (VSCode/gitui lesson: color reads faster than
        // letters) — the cursor line's EOL note carries the words
        return mark("●", t.severity(sev));
    }
    // git signs: add, change, deletion after (only for the working
    // buffer — surfaces and commit messages have no base, so no signs)
    // the four states in one column: unstaged sign wins; staged-only
    // lines get the committed-adjacent tint (0014 wave 4)
    if !view.body.commit_message {
        if let Some(sign) = view.marks.sign(view.doc, line_idx + 1) {
            return mark("▎", t.git_sign(sign));
        }
        if view.marks.staged(view.doc, line_idx + 1) {
            return mark("▎", t.dim(t.diff_add));
        }
    }
    mark(" ", t.muted)
}
