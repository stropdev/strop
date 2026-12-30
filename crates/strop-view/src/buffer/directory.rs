//! A folder row: the buffer text is the entry's name, styled by kind;
//! size and age (or, for an edited row, what `:w` will do with it) are
//! virtual text in a column measured once per listing. The pending-change
//! words come from the engine's `Draft::row_change`, the same function the
//! batch is compiled with, so the row never says something `:w` won't do.
use crate::block::Painted;
use crate::style::Tokens;
use ratatui::{
    style::{Modifier, Style},
    text::Span,
};
use strop_core::workspace::{EntryKind, Observation};
use strop_engine::view::rows::directory::{DirectoryRow, DirectoryRows, Placeholder};

#[cfg(test)]
mod tests;

/// Width of the formatted `{size:>5}  {age:>3}` metadata column.
const METADATA_WIDTH: usize = 10;
/// Gap between the metadata column and a pending change label (`new`, `was …`).
const CHANGE_GAP: usize = 3;

pub(super) fn row(
    t: &Tokens,
    directory: &dyn DirectoryRows,
    now: i64,
    line: usize,
    text: ropey::RopeSlice<'_>,
    focused: bool,
) -> Option<Painted<'static>> {
    let name = text.to_string();
    let quiet = Style::default().fg(t.muted);
    let pending = Style::default().fg(t.diff.add);
    let row_bg = focused.then_some(t.cursorline);
    if name.is_empty() {
        let quiet = match row_bg {
            Some(bg) => quiet.bg(bg),
            None => quiet,
        };
        let note = (line == 0 && directory.nothing_visible())
            .then(|| (placeholder(directory).to_string(), quiet));
        return Some(Painted {
            row_bg,
            note,
            ..Default::default()
        });
    }
    let (kind, observation, change) = match directory.row(line, &name)? {
        DirectoryRow::Entry(observation) => (observation.kind, Some(observation), None),
        DirectoryRow::Renamed { observation, was } => (
            observation.kind,
            Some(observation),
            Some(format!("was {was}")),
        ),
        DirectoryRow::Copy { observation, of } => (
            observation.kind,
            Some(observation),
            Some(format!("copy of {of}")),
        ),
        DirectoryRow::New => (
            if name.ends_with('/') {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            None,
            Some("new".to_string()),
        ),
    };
    let color = match kind {
        EntryKind::Directory => t.secondary,
        EntryKind::SymbolicLink => t.syn.function,
        EntryKind::Unknown => t.muted,
        EntryKind::File
        | EntryKind::Fifo
        | EntryKind::Socket
        | EntryKind::BlockDevice
        | EntryKind::CharacterDevice => t.text,
    };
    let style = if focused || kind == EntryKind::Directory {
        Style::default().fg(color).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(color)
    };
    let width = strop_engine::view::clip::width(&name);
    let quiet = match row_bg {
        Some(bg) => quiet.bg(bg),
        None => quiet,
    };
    let pending = match row_bg {
        Some(bg) => pending.bg(bg),
        None => pending,
    };
    let mut spans = vec![Span::styled(name, style)];
    match directory
        .name_width()
        .checked_sub(width)
        .filter(|&pad| pad >= 2)
    {
        Some(pad) => {
            if let Some(meta) = observation.and_then(|obs| metadata(obs, now)) {
                spans.push(Span::styled(format!("{}{meta}", " ".repeat(pad)), quiet));
                if let Some(tag) = change {
                    spans.push(Span::styled(
                        format!("{}{tag}", " ".repeat(CHANGE_GAP)),
                        pending,
                    ));
                }
            } else if let Some(tag) = change {
                let total = pad
                    .saturating_add(METADATA_WIDTH)
                    .saturating_add(CHANGE_GAP);
                spans.push(Span::styled(format!("{}{tag}", " ".repeat(total)), pending));
            }
        }
        None => {
            if let Some(tag) = change {
                spans.push(Span::styled(
                    format!("{}{tag}", " ".repeat(CHANGE_GAP)),
                    pending,
                ));
            }
        }
    }
    Some(Painted {
        text: spans,
        row_bg,
        ..Default::default()
    })
}

/// What an empty folder, or a filter that matches nothing, says on row 1.
fn placeholder(directory: &dyn DirectoryRows) -> &'static str {
    match directory.placeholder() {
        Placeholder::EmptyFolder => "empty folder  ·  o adds a name, :w creates it",
        Placeholder::NothingMatches => "nothing matches  ·  :filter clears",
        Placeholder::OnlyDotfiles => "only dotfiles here  ·  g. shows them",
        Placeholder::CutShort => "nothing matches in this cut-short listing",
        Placeholder::Incomplete => "listing incomplete  ·  :e lists it again",
    }
}

/// `   8.5K   1d`: a size column (blank for a folder) and an age column.
fn metadata(observation: &Observation, now: i64) -> Option<String> {
    let size = match (observation.kind, observation.size) {
        (EntryKind::Directory, _) | (_, None) => String::new(),
        (_, Some(size)) => human_size(size),
    };
    let age = observation
        .modified
        .map(|modified| age(now.saturating_sub(modified.seconds)))
        .unwrap_or_default();
    Some(format!("{size:>5}  {age:>3}"))
}

/// `96`, `8.5K`, `190K`, `2.8M`: three significant characters at most.
pub(super) fn human_size(size: u64) -> String {
    if size < 1000 {
        return size.to_string();
    }
    let units = ['K', 'M', 'G', 'T', 'P', 'E'];
    let mut value = size as f64 / 1024.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < units.len() {
        value /= 1024.0;
        unit += 1;
    }
    if value < 9.95 {
        format!("{value:.1}{}", units[unit])
    } else {
        format!("{value:.0}{}", units[unit])
    }
}

/// `now`, `5m`, `5h`, `3d`, `2w`, `1y`.
pub(super) fn age(seconds: i64) -> String {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    const WEEK: i64 = 7 * DAY;
    const YEAR: i64 = 365 * DAY;
    match seconds {
        ..MINUTE => "now".into(),
        MINUTE..HOUR => format!("{}m", seconds / MINUTE),
        HOUR..DAY => format!("{}h", seconds / HOUR),
        DAY..WEEK => format!("{}d", seconds / DAY),
        WEEK..YEAR => format!("{}w", seconds / WEEK),
        YEAR.. => format!("{}y", seconds / YEAR),
    }
}
