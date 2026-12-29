//! Pending-key cards (#1044). Positions and clipping are in display cells;
//! only the ink and the title rule are left to the frontend.

use std::borrow::Cow;

use crate::view::clip::{clip_end, width};
use crate::view::{CardRow, CellRect};
use columns::{Column, GAP};

mod columns;
#[cfg(test)]
mod tests;

/// The title, first column and overflow count start at the same inset.
pub const INSET: u16 = 2;
const PLANNED: &str = " (soon)";

#[derive(Debug)]
pub struct Layout<'a> {
    /// Includes the title rule and, on overflow, the final count row.
    pub area: CellRect,
    pub rows: Vec<Row<'a>>,
    /// Omitted choices, not group headings or display lines.
    pub hidden: usize,
}

/// Absolute screen positions. The optional heading sits one row above the key.
#[derive(Debug)]
pub struct Row<'a> {
    pub x: u16,
    pub y: u16,
    pub heading: Option<Cow<'static, str>>,
    pub key: Cow<'a, str>,
    pub label_x: u16,
    pub label: Cow<'a, str>,
    pub live: bool,
}

struct Choice<'a> {
    row: &'a CardRow,
    count: usize,
    starts_group: bool,
    heading_cells: usize,
    key: Cow<'a, str>,
    key_cells: usize,
    label_cells: usize,
}

fn consecutive(a: &CardRow, b: &CardRow) -> bool {
    matches!((a.key.as_bytes(), b.key.as_bytes()), ([x], [y])
        if x.is_ascii_digit() && y.is_ascii_digit() && x.saturating_add(1) == *y)
        && a.group == b.group
        && a.label == b.label
        && a.live == b.live
}

fn measure(rows: &[CardRow]) -> Vec<Choice<'_>> {
    let grouped = rows
        .first()
        .is_some_and(|first| rows.iter().any(|row| row.group != first.group));
    let mut previous = None;
    let mut choices = Vec::with_capacity(rows.len());
    for range in rows.chunk_by(consecutive) {
        let (Some(row), Some(last)) = (range.first(), range.last()) else {
            continue;
        };
        let key = if range.len() == 1 {
            Cow::Borrowed(row.key.as_str())
        } else {
            Cow::Owned(format!("{}-{}", row.key, last.key))
        };
        choices.push(Choice {
            row,
            count: range.len(),
            starts_group: previous != Some(row.group),
            heading_cells: if grouped { width(row.group) } else { 0 },
            key_cells: width(&key),
            key,
            label_cells: width(&row.label).saturating_add(if row.live { 0 } else { PLANNED.len() }),
        });
        previous = Some(row.group);
    }
    choices
}

fn cells(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

fn position<'a>(items: Vec<Choice<'a>>, columns: &[Column], area: CellRect) -> Vec<Row<'a>> {
    let mut rows = Vec::with_capacity(items.len());
    let mut items = items.into_iter();
    let mut left = usize::from(INSET);
    let right = usize::from(area.width);
    // Prefer even stops, shifting a stop only to clear its neighbour or
    // leave enough room for the remaining measured columns.
    let step = usize::from(area.width).div_ceil(columns.len().max(1));
    let mut remaining = columns
        .iter()
        .map(|c| c.width().saturating_add(GAP))
        .fold(0usize, usize::saturating_add);
    for (index, column) in columns.iter().enumerate() {
        let latest = right.saturating_sub(remaining.saturating_sub(GAP));
        let stop = usize::from(INSET).saturating_add(index.saturating_mul(step));
        let x = stop.min(latest).max(left);
        let room = column.width().min(right.saturating_sub(x));
        let keys = column.keys.min(room.saturating_sub(GAP).saturating_sub(1));
        let labels = room.saturating_sub(keys).saturating_sub(GAP);
        let mut y = area.y.saturating_add(1);
        for (line, item) in items.by_ref().take(column.len).enumerate() {
            let row = item.row;
            let heading = (item.heading_cells > 0 && (line == 0 || item.starts_group))
                .then(|| clip_end(row.group, room));
            y = y.saturating_add(u16::from(heading.is_some()));
            let label = if !row.live && labels > PLANNED.len() {
                let name = clip_end(&row.label, labels.saturating_sub(PLANNED.len()));
                Cow::Owned(format!("{name}{PLANNED}"))
            } else {
                clip_end(&row.label, labels)
            };
            rows.push(Row {
                x: area.x.saturating_add(cells(x)),
                y,
                heading,
                key: match item.key {
                    Cow::Borrowed(key) => clip_end(key, keys),
                    Cow::Owned(range) => Cow::Owned(range),
                },
                label_x: area
                    .x
                    .saturating_add(cells(x.saturating_add(keys).saturating_add(GAP))),
                label,
                live: row.live,
            });
            y = y.saturating_add(1);
        }
        let stride = column.width().saturating_add(GAP);
        left = x.saturating_add(stride);
        remaining = remaining.saturating_sub(stride);
    }
    rows
}

/// Dock directly above the modeline and any echo. If the caret is in the
/// way, use the space above it, shortening the card only if neither side
/// has room for half the frame. `caret` is an absolute screen row.
pub fn layout(
    rows: &[CardRow],
    frame: CellRect,
    echo_rows: u16,
    caret: Option<u16>,
) -> Option<Layout<'_>> {
    if frame.width < 12 || frame.height < 6 || rows.is_empty() {
        return None;
    }
    let modeline = frame.height.saturating_sub(1);
    let caret = caret
        .and_then(|y| y.checked_sub(frame.y))
        .filter(|&y| y < modeline)
        .unwrap_or(modeline);
    // The echo itself steps above the caret when it would cover it.
    let bottom = if caret >= modeline.saturating_sub(echo_rows) {
        caret.saturating_sub(echo_rows)
    } else {
        modeline.saturating_sub(echo_rows)
    };
    let above = caret.min(bottom);
    let below = bottom.saturating_sub(caret.saturating_add(1));
    let budget = frame.height.div_euclid(2).min(above.max(below));
    if budget < 2 {
        return None;
    }
    let items = measure(rows);
    let room = usize::from(frame.width.saturating_sub(INSET));
    let fit = |height| columns::fit(&items, room, height, frame.width <= 48);
    let body = usize::from(budget.saturating_sub(1));
    let mut columns = fit(body);
    let shown = |cols: &[Column]| {
        cols.iter()
            .map(|c| c.len)
            .fold(0usize, usize::saturating_add)
    };
    if shown(&columns) < items.len() {
        columns = fit(body.saturating_sub(1)); // the count needs a line
    }
    let hidden = items
        .iter()
        .skip(shown(&columns))
        .map(|item| item.count)
        .fold(0usize, usize::saturating_add);
    let height = cells(columns.iter().map(|c| c.height).max().unwrap_or(0))
        .saturating_add(1)
        .saturating_add(u16::from(hidden > 0));
    let end = if height <= below { bottom } else { above };
    let area = CellRect::new(
        frame.x,
        frame.y.saturating_add(end.saturating_sub(height)),
        frame.width,
        height,
    );
    Some(Layout {
        area,
        rows: position(items, &columns, area),
        hidden,
    })
}
