//! Real review text, with replacement file facts and the status diff rail.
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use strop_engine::view::rows::review::{ReviewRow, SearchTitle};
use strop_git::LineOrigin;

use super::owner::Row;
use super::{PaneView, Tokens};
use crate::block::gutter::{self, Sign};
use crate::block::{self, diff_line, heading, Painted};
use crate::file_name;

pub(super) fn painted<'a>(
    t: &Tokens,
    review: &'a ReviewRow,
    view: &PaneView,
    row: &Row<'_>,
    width: usize,
) -> Painted<'a> {
    let sign = if row.cursor {
        Sign::Cursor
    } else {
        Sign::Blank
    };
    let mut painted = Painted {
        gutter: gutter::list(t, sign),
        ..Default::default()
    };
    match review {
        ReviewRow::SearchHeading { title, .. } => match title {
            SearchTitle::Plan {
                find,
                with,
                included,
                files,
            } => {
                let text: std::borrow::Cow<'_, str> = row.text.into();
                if let Some(lead) = title_spans(t, &text, find, with.as_ref()) {
                    let noun = if *files == 1 { "file" } else { "files" };
                    let fact = vec![block::muted(t, format!("{included} in {files} {noun} "))];
                    painted.text = facts(lead, fact, width);
                }
            }
            SearchTitle::Report { warning } => {
                painted.row_fg = Some(if *warning { t.diag.warning } else { t.text });
            }
        },
        ReviewRow::SearchFile { added, deleted } => {
            let text: std::borrow::Cow<'_, str> = row.text.into();
            let name = file_name::spans(&text, file_name::Role::Heading, t);
            let mut stats = heading::stats(t, *added, *deleted);
            stats.push(Span::raw(" "));
            painted.text = facts(name.into(), stats, width);
        }
        ReviewRow::SearchLine(line) => {
            painted.gutter = diff_line::hunk_gutter(
                t,
                sign,
                view.body.rows.review_rail(view.doc, row.line, width),
                line.origin(),
                [line.old, line.new],
                view.hscroll.get() != 0,
            );
            if line.origin() == LineOrigin::Context {
                painted.row_fg = Some(t.secondary);
            }
            painted.search_line = Some(line);
        }
        ReviewRow::Heading | ReviewRow::File => painted.row_fg = Some(t.text),
        ReviewRow::Hunk => {
            painted.row_fg = Some(t.muted);
            painted.row_bg = Some(t.surface);
        }
        ReviewRow::Removed => {
            painted.row_fg = Some(t.diff.del);
            painted.row_bg = diff_line::origin_bg(t, LineOrigin::Deletion);
        }
        ReviewRow::Added => {
            painted.row_fg = Some(t.diff.add);
            painted.row_bg = diff_line::origin_bg(t, LineOrigin::Addition);
        }
        ReviewRow::Warning => painted.row_fg = Some(t.diag.warning),
        ReviewRow::Context => {}
    }
    if row.cursor && painted.search_line.is_none() {
        painted.row_bg = Some(t.cursorline);
    }
    painted
}

/// A long buffer line must still scroll to its real end. Sacrifice the
/// virtual count before clipping any bytes of a path or expression.
fn facts(lead: Vec<Span<'static>>, fact: Vec<Span<'static>>, width: usize) -> Vec<Span<'static>> {
    let required = heading::spans_width(&lead)
        .saturating_add(heading::spans_width(&fact))
        .saturating_add(2);
    if required > width {
        lead
    } else {
        block::fact_row(lead, fact, width)
    }
}

fn title_spans(
    t: &Tokens,
    text: &str,
    find: &std::ops::Range<usize>,
    with: Option<&std::ops::Range<usize>>,
) -> Option<Vec<Span<'static>>> {
    let mut lead = vec![
        block::muted(t, text.get(..find.start)?),
        Span::styled(
            text.get(find.clone())?.to_owned(),
            Style::default().fg(t.diff.del),
        ),
    ];
    if let Some(with) = with {
        lead.push(block::muted(t, text.get(find.end..with.start)?));
        lead.push(Span::styled(
            text.get(with.clone())?.to_owned(),
            Style::default().fg(t.diff.add).add_modifier(Modifier::BOLD),
        ));
    }
    Some(lead)
}
