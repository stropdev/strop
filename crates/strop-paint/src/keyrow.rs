//! The input owner's bottom row. Fit whole hints in display cells before
//! the painter chooses inks. A short form replaces a whole key/label pair.
use crate::{clip::width, Chip, StatusLine};

pub const CHIP_CELLS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BottomRow {
    Status(StatusLine),
    Keys(KeyRow),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyHint {
    pub keys: &'static str,
    pub label: &'static str,
    pub short: Option<(&'static str, &'static str)>,
    /// Higher ranks leave first. Zero stays until the row is physically too small.
    pub rank: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRow {
    pub chip: Chip,
    /// A bold subject and its quieter description, e.g. `sh` and `in tally`.
    pub context: Option<(String, String)>,
    pub hints: Vec<KeyHint>,
    pub right: Option<String>,
    pub position: Option<String>,
    pub recording: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    Chip(usize),
    Gap(usize),
    Name(&'a str),
    Quiet(&'a str),
    Keys(&'static str),
    Position(&'a str),
    Recording,
}

impl Piece<'_> {
    fn cells(self) -> usize {
        match self {
            Self::Chip(n) | Self::Gap(n) => n,
            Self::Name(s) | Self::Quiet(s) | Self::Position(s) => width(s),
            Self::Keys(s) => width(s),
            Self::Recording => 3,
        }
    }
}

fn cells(parts: &[Piece<'_>]) -> usize {
    parts
        .iter()
        .map(|p| p.cells())
        .fold(0, usize::saturating_add)
}

/// Full, short, then drop by rank. When even the mandatory groups cannot
/// coexist, keep the chip and as many whole rank-zero hints as possible.
pub fn fit(row: &KeyRow, columns: u16) -> Vec<Piece<'_>> {
    let columns = usize::from(columns);
    let mut pieces = vec![Piece::Chip(columns.min(CHIP_CELLS))];
    let mut right = row.right.as_deref();
    let mut position = row.position.as_deref();
    let mut recording = row.recording;
    let mut short = false;
    let mut rank = u8::MAX;
    let mut context = row.context.as_ref();
    loop {
        pieces.truncate(1);
        if let Some((name, detail)) = context {
            pieces.extend([Piece::Gap(1), Piece::Name(name)]);
            if !detail.is_empty() {
                pieces.extend([Piece::Gap(1), Piece::Quiet(detail)]);
            }
        }
        let mut highest = 0;
        for (i, hint) in row.hints.iter().filter(|h| h.rank <= rank).enumerate() {
            highest = highest.max(hint.rank);
            let (key, label) = hint
                .short
                .filter(|_| short)
                .unwrap_or((hint.keys, hint.label));
            pieces.extend([
                Piece::Gap(if i == 0 { 2 } else { 3 }),
                Piece::Keys(key),
                Piece::Gap(1),
                Piece::Quiet(label),
            ]);
        }
        let tail = pieces.len();
        if recording {
            pieces.extend([Piece::Gap(2), Piece::Recording]);
        }
        if let Some(text) = right {
            pieces.extend([Piece::Gap(2), Piece::Quiet(text)]);
        }
        if let Some(text) = position {
            pieces.extend([Piece::Gap(2), Piece::Position(text)]);
        }
        if tail < pieces.len() {
            pieces.push(Piece::Gap(1));
        }
        let used = cells(&pieces);
        if used <= columns {
            pieces.insert(tail, Piece::Gap(columns.saturating_sub(used)));
            return pieces;
        }
        if !short {
            short = true;
        } else if highest > 0 {
            rank = highest.saturating_sub(1);
        } else if context.is_some() {
            context = None;
        } else if right.is_some() {
            right = None;
        } else if position.is_some() {
            position = None;
        } else if recording {
            recording = false;
        } else {
            // Only the chip and four pieces per mandatory hint remain.
            while cells(&pieces) > columns {
                pieces.truncate(pieces.len().saturating_sub(4));
            }
            return pieces;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ChipTone;

    #[test]
    fn whole_hints_at_every_width() {
        let row = KeyRow {
            chip: Chip {
                label: "FILES",
                tone: ChipTone::Insert,
            },
            context: Some(("界".into(), "in tally".into())),
            hints: vec![
                KeyHint {
                    keys: "enter",
                    label: "open",
                    short: None,
                    rank: 0,
                },
                KeyHint {
                    keys: "alt-v",
                    label: "split right",
                    short: Some(("alt-v", "right")),
                    rank: 1,
                },
                KeyHint {
                    keys: "alt-s",
                    label: "split below",
                    short: Some(("alt-s", "below")),
                    rank: 1,
                },
                KeyHint {
                    keys: "ctrl-x",
                    label: "close",
                    short: Some(("^x", "close")),
                    rank: 2,
                },
                KeyHint {
                    keys: "ctrl-space",
                    label: "filters",
                    short: Some(("^space", "filters")),
                    rank: 3,
                },
                KeyHint {
                    keys: "esc",
                    label: "close",
                    short: None,
                    rank: 0,
                },
            ],
            right: Some("main*".into()),
            position: Some("1:3".into()),
            recording: false,
        };
        for n in 0..=160 {
            let pieces = fit(&row, n);
            assert!(cells(&pieces) <= usize::from(n));
            assert_eq!(pieces.first(), Some(&Piece::Chip(usize::from(n).min(10))));
            if n >= 34 {
                assert!(
                    pieces.contains(&Piece::Keys("enter")) && pieces.contains(&Piece::Keys("esc")),
                    "{n}: {pieces:?}"
                );
            }
            if n >= 47 {
                assert!(
                    pieces.contains(&Piece::Position("1:3"))
                        && pieces.contains(&Piece::Quiet("main*"))
                );
            }
            for (i, piece) in pieces.iter().enumerate() {
                if let Piece::Keys(key) = piece {
                    assert!(row.hints.iter().any(|h| {
                        let matches = |(k, label)| {
                            *key == k && pieces.get(i + 2) == Some(&Piece::Quiet(label))
                        };
                        matches((h.keys, h.label)) || h.short.is_some_and(matches)
                    }));
                }
            }
        }
        assert!(fit(&row, 160).contains(&Piece::Keys("ctrl-space")));
        assert!(fit(&row, 108).contains(&Piece::Keys("^x")));
        assert!(!fit(&row, 100).contains(&Piece::Keys("^space")));
        assert!(fit(&row, 100).contains(&Piece::Keys("alt-v")));
        // A1's synthetic list: at 100 columns the short forms should keep
        // splits, close and filters together without advertising future keys.
        let list = KeyRow {
            context: None,
            right: None,
            position: None,
            ..row
        };
        let pieces = fit(&list, 100);
        for key in ["enter", "alt-v", "alt-s", "^x", "^space", "esc"] {
            assert!(pieces.contains(&Piece::Keys(key)), "{pieces:?}");
        }
    }
}
