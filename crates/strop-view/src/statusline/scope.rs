//! The breadcrumb (0107 §4): the names of the symbols that contain the
//! cursor, outer to inner, `outer › inner`, in the slot the layout gave
//! it. When the slot is narrower than the chain, whole outer segments
//! leave first behind one `…`, then the innermost name is cut at its end:
//! the innermost name is the last thing to lose a cell.

use std::borrow::Cow;

use ratatui::style::Style;

use crate::style::Tokens;
use strop_engine::view::clip::{clip_end, width};
use strop_engine::view::SEGMENT_CAP;

use super::Row;

/// `›` between two segments, one cell either side.
const SEPARATOR: &str = " › ";
const SEPARATOR_CELLS: usize = 3;
/// `…` and its separator, standing for every dropped outer segment.
const ELIDED_CELLS: usize = 1 + SEPARATOR_CELLS;

/// What the slot shows: the kept segments, outermost first, each cut to
/// [`SEGMENT_CAP`], and whether outer segments were dropped.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Shown<'a> {
    pub elided: bool,
    pub segments: Vec<Cow<'a, str>>,
}

impl Shown<'_> {
    /// The cells this takes on the row.
    pub(super) fn cells(&self) -> usize {
        let names: usize = self.segments.iter().map(|segment| width(segment)).sum();
        let separators = SEPARATOR_CELLS.saturating_mul(self.segments.len().saturating_sub(1));
        names
            .saturating_add(separators)
            .saturating_add(if self.elided { ELIDED_CELLS } else { 0 })
    }
}

/// The breadcrumb `names` in at most `cells` cells (§4.3): whole if it
/// fits; else drop outer segments, outermost first, behind one `…`; else
/// cut the innermost name's end.
pub(super) fn fit(names: &[String], cells: usize) -> Shown<'_> {
    let segments: Vec<Cow<'_, str>> = names
        .iter()
        .map(|name| clip_end(name, SEGMENT_CAP))
        .collect();
    let widths: Vec<usize> = segments.iter().map(|segment| width(segment)).collect();
    let chain = |from: usize| -> usize {
        widths
            .get(from..)
            .unwrap_or_default()
            .iter()
            .sum::<usize>()
            .saturating_add(
                SEPARATOR_CELLS.saturating_mul(widths.len().saturating_sub(from).saturating_sub(1)),
            )
    };
    let Some(innermost) = segments.len().checked_sub(1) else {
        return Shown {
            elided: false,
            segments,
        };
    };
    if chain(0) <= cells {
        return Shown {
            elided: false,
            segments,
        };
    }
    if let Some(from) =
        (1..=innermost).find(|&from| ELIDED_CELLS.saturating_add(chain(from)) <= cells)
    {
        return Shown {
            elided: true,
            segments: segments.into_iter().skip(from).collect(),
        };
    }
    let last = names.get(innermost).map_or("", String::as_str);
    if innermost > 0 && cells > ELIDED_CELLS {
        return Shown {
            elided: true,
            segments: vec![clip_end(last, cells.saturating_sub(ELIDED_CELLS))],
        };
    }
    Shown {
        elided: false,
        segments: vec![clip_end(last, cells)],
    }
}

/// Draw the breadcrumb into its slot (§4.2, #1189): the innermost name in
/// `fg.secondary`, outer names, `…` and `›` in `fg.muted` (clearing 4.5:1 on
/// surface across all four themes). The slot is padded so nothing after it
/// moves while the cursor does.
pub(super) fn draw<'a>(row: &mut Row<'a>, names: &'a [String], cells: usize, t: &Tokens) {
    let shown = fit(names, cells);
    let quiet = Style::default().fg(t.muted);
    let used = shown.cells();
    if shown.elided {
        row.push("…", quiet);
        row.push(SEPARATOR, quiet);
    }
    let last = shown.segments.len().saturating_sub(1);
    for (at, segment) in shown.segments.into_iter().enumerate() {
        if at > 0 {
            row.push(SEPARATOR, quiet);
        }
        let ink = if at == last { t.secondary } else { t.muted };
        row.push(segment, Style::default().fg(ink));
    }
    row.pad(cells.saturating_sub(used));
}
