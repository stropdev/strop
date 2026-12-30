//! The input owner's bottom row. Fit whole hints in display cells before
//! the painter chooses inks. A short form replaces a whole key/label pair.
use crate::view::{clip::width, Chip, StatusLine};

pub const CHIP_CELLS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BottomRow {
    Status(StatusLine),
    Keys(KeyRow),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyHint {
    pub keys: &'static str,
    pub label: std::borrow::Cow<'static, str>,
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
    /// A pending key prefix or count shown in bold at the right (e.g. `2d`).
    pub pending: Option<String>,
    pub right: Option<String>,
    pub position: Option<String>,
    pub recording: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    Chip(&'a Chip, usize),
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
            Self::Chip(_, n) | Self::Gap(n) => n,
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
    fit_line(Line::Bottom(row), usize::from(columns))
}

/// Only the cells left over after wrapping the message. Hints and detail
/// stay together on the right, with a blank cell at the edge.
pub fn fit_notice<'a>(
    hints: &'a [KeyHint],
    right: Option<&'a str>,
    cells: usize,
) -> Vec<Piece<'a>> {
    if hints.is_empty() && right.is_none() {
        return Vec::new();
    }
    fit_line(Line::Notice { hints, right }, cells.saturating_sub(1))
}

enum Line<'a> {
    Bottom(&'a KeyRow),
    Notice {
        hints: &'a [KeyHint],
        right: Option<&'a str>,
    },
}

/// The optional parts of one fitted row and how far its hints are reduced.
struct Fitting<'a> {
    hints: &'a [KeyHint],
    context: Option<&'a (String, String)>,
    pending: Option<&'a str>,
    right: Option<&'a str>,
    position: Option<&'a str>,
    recording: bool,
    short: bool,
    rank: u8,
}

impl<'a> Fitting<'a> {
    /// Append context, hints and the right-hand tail. Returns where the
    /// tail starts and the highest rank shown.
    fn append(&self, pieces: &mut Vec<Piece<'a>>) -> (usize, u8) {
        if let Some((name, detail)) = self.context {
            pieces.extend([Piece::Gap(1), Piece::Name(name)]);
            if !detail.is_empty() {
                pieces.extend([Piece::Gap(1), Piece::Quiet(detail)]);
            }
        }
        let mut highest = 0;
        let shown = self.hints.iter().filter(|h| h.rank <= self.rank);
        for (i, hint) in shown.enumerate() {
            highest = highest.max(hint.rank);
            let (key, label) = hint
                .short
                .filter(|_| self.short)
                .unwrap_or((hint.keys, hint.label.as_ref()));
            pieces.extend([
                Piece::Gap(if i == 0 { 2 } else { 3 }),
                Piece::Keys(key),
                Piece::Gap(1),
                Piece::Quiet(label),
            ]);
        }
        let tail = pieces.len();
        if let Some(text) = self.pending {
            pieces.extend([Piece::Gap(2), Piece::Name(text)]);
        }
        if self.recording {
            pieces.extend([Piece::Gap(2), Piece::Recording]);
        }
        if let Some(text) = self.right {
            pieces.extend([Piece::Gap(2), Piece::Quiet(text)]);
        }
        if let Some(text) = self.position {
            pieces.extend([Piece::Gap(2), Piece::Position(text)]);
        }
        (tail, highest)
    }

    /// Give up the next least important thing. False when only the
    /// mandatory hints are left.
    fn shed(&mut self, highest: u8) -> bool {
        if !self.short && highest > 0 {
            self.short = true;
        } else if highest > 0 {
            self.rank = highest.saturating_sub(1);
        } else if self.context.is_some() {
            self.context = None;
        } else if !self.short {
            self.short = true;
        } else if self.right.is_some() {
            self.right = None;
        } else if self.position.is_some() {
            self.position = None;
        } else if self.recording {
            self.recording = false;
        } else if self.pending.is_some() {
            self.pending = None;
        } else {
            return false;
        }
        true
    }
}

fn fit_line(line: Line<'_>, columns: usize) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut fitting = match line {
        Line::Bottom(row) => {
            pieces.push(Piece::Chip(&row.chip, columns.min(CHIP_CELLS)));
            Fitting {
                hints: row.hints.as_slice(),
                context: row.context.as_ref(),
                pending: row.pending.as_deref(),
                right: row.right.as_deref(),
                position: row.position.as_deref(),
                recording: row.recording,
                short: false,
                rank: u8::MAX,
            }
        }
        Line::Notice { hints, right } => Fitting {
            hints,
            context: None,
            pending: None,
            right,
            position: None,
            recording: false,
            short: false,
            rank: u8::MAX,
        },
    };
    let prefix = pieces.len();
    loop {
        pieces.truncate(prefix);
        let (tail, highest) = fitting.append(&mut pieces);
        if prefix > 0 && tail < pieces.len() {
            pieces.push(Piece::Gap(1));
        }
        let used = cells(&pieces);
        if used <= columns {
            let gap = if prefix == 0 { 0 } else { tail };
            pieces.insert(gap, Piece::Gap(columns.saturating_sub(used)));
            return pieces;
        }
        if !fitting.shed(highest) {
            break;
        }
    }
    // Only the optional chip and four pieces per mandatory hint remain.
    while cells(&pieces) > columns {
        pieces.truncate(pieces.len().saturating_sub(4));
    }
    if prefix == 0 {
        pieces.insert(0, Piece::Gap(columns.saturating_sub(cells(&pieces))));
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::ChipTone;

    #[test]
    fn notice_hints_fit_the_space_after_the_text() {
        let hints = [
            KeyHint {
                keys: "ctrl-c",
                label: "cancel".into(),
                short: Some(("^c", "cancel")),
                rank: 0,
            },
            KeyHint {
                keys: "?",
                label: "help".into(),
                short: None,
                rank: 1,
            },
        ];
        for width in 0..60 {
            let pieces = fit_notice(&hints, None, width);
            assert!(cells(&pieces) <= width.saturating_sub(1));
            assert_eq!(pieces.contains(&Piece::Quiet("cancel")), width >= 12);
            assert_eq!(pieces.contains(&Piece::Quiet("help")), width >= 21);
            assert_eq!(pieces.contains(&Piece::Keys("ctrl-c")), width >= 25);
        }
    }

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
                    label: "open".into(),
                    short: None,
                    rank: 0,
                },
                KeyHint {
                    keys: "alt-v",
                    label: "split right".into(),
                    short: Some(("alt-v", "right")),
                    rank: 1,
                },
                KeyHint {
                    keys: "alt-s",
                    label: "split below".into(),
                    short: Some(("alt-s", "below")),
                    rank: 1,
                },
                KeyHint {
                    keys: "ctrl-x",
                    label: "close".into(),
                    short: Some(("^x", "close")),
                    rank: 2,
                },
                KeyHint {
                    keys: "ctrl-space",
                    label: "filters".into(),
                    short: Some(("^space", "filters")),
                    rank: 3,
                },
                KeyHint {
                    keys: "esc",
                    label: "close".into(),
                    short: None,
                    rank: 0,
                },
            ],
            pending: None,
            right: Some("main*".into()),
            position: Some("1:3".into()),
            recording: false,
        };
        for n in 0..=160 {
            let pieces = fit(&row, n);
            assert!(cells(&pieces) <= usize::from(n));
            assert_eq!(
                pieces.first(),
                Some(&Piece::Chip(&row.chip, usize::from(n).min(10)))
            );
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
                        let matches = |(k, label): (&str, &str)| {
                            *key == k && pieces.get(i + 2) == Some(&Piece::Quiet(label))
                        };
                        matches((h.keys, h.label.as_ref())) || h.short.is_some_and(matches)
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

    #[test]
    fn context_key_row_drops_context_before_keys_at_narrow_widths() {
        let row = KeyRow {
            chip: Chip {
                label: "INSERT",
                tone: ChipTone::Insert,
            },
            context: Some(("sh".into(), "in tally".into())),
            hints: vec![KeyHint {
                keys: "ctrl-\\ ctrl-n",
                label: "back to the editor keys".into(),
                short: Some(("ctrl-\\ ctrl-n", "editor")),
                rank: 0,
            }],
            pending: None,
            right: Some("main*".into()),
            position: Some("3:3".into()),
            recording: false,
        };
        for columns in [100, 80] {
            let pieces = fit(&row, columns);
            assert_eq!(cells(&pieces), usize::from(columns));
            assert!(pieces.contains(&Piece::Name("sh")), "{columns}: {pieces:?}");
            assert!(
                pieces.contains(&Piece::Quiet("in tally")),
                "{columns}: {pieces:?}"
            );
            assert!(
                pieces.contains(&Piece::Keys("ctrl-\\ ctrl-n")),
                "{columns}: {pieces:?}"
            );
            assert!(
                pieces.contains(&Piece::Quiet("back to the editor keys")),
                "{columns}: {pieces:?}"
            );
            assert!(
                pieces.contains(&Piece::Quiet("main*")),
                "{columns}: {pieces:?}"
            );
            assert!(
                pieces.contains(&Piece::Position("3:3")),
                "{columns}: {pieces:?}"
            );
        }
        let compact = fit(&row, 48);
        assert_eq!(cells(&compact), 48);
        assert!(!compact.contains(&Piece::Name("sh")), "{compact:?}");
        assert!(!compact.contains(&Piece::Quiet("in tally")), "{compact:?}");
        assert!(
            compact.contains(&Piece::Keys("ctrl-\\ ctrl-n")),
            "{compact:?}"
        );
        assert!(compact.contains(&Piece::Quiet("editor")), "{compact:?}");
        assert!(compact.contains(&Piece::Quiet("main*")), "{compact:?}");
        assert!(compact.contains(&Piece::Position("3:3")), "{compact:?}");
        for columns in 0..=120 {
            let pieces = fit(&row, columns);
            assert!(cells(&pieces) <= usize::from(columns));
            if columns >= 32 {
                assert!(
                    pieces.contains(&Piece::Keys("ctrl-\\ ctrl-n")),
                    "{columns}: {pieces:?}"
                );
            }
            if pieces.contains(&Piece::Name("sh")) {
                assert!(
                    pieces.contains(&Piece::Keys("ctrl-\\ ctrl-n")),
                    "context must never outlive the escape keys at {columns}: {pieces:?}"
                );
            }
        }
        // When all hints are optional (rank > 0), they drop before context (e.g.
        // ambiguous replace reason at 48 columns).
        let reason = KeyRow {
            chip: Chip {
                label: "SEARCH",
                tone: ChipTone::Insert,
            },
            context: Some(("replace needs one search term".into(), String::new())),
            hints: vec![
                KeyHint {
                    keys: "tab",
                    label: "field".into(),
                    short: None,
                    rank: 1,
                },
                KeyHint {
                    keys: "esc",
                    label: "keys".into(),
                    short: None,
                    rank: 1,
                },
            ],
            pending: None,
            right: None,
            position: None,
            recording: false,
        };
        let narrow = fit(&reason, 48);
        assert!(
            narrow.contains(&Piece::Name("replace needs one search term")),
            "{narrow:?}"
        );
    }

    #[test]
    fn folder_row_drops_lowest_ranked_hints_at_48_and_for_pending_keys() {
        let mut row = KeyRow {
            chip: Chip {
                label: "FOLDER",
                tone: ChipTone::Normal,
            },
            context: None,
            hints: vec![
                KeyHint {
                    keys: "enter",
                    label: "open".into(),
                    short: None,
                    rank: 0,
                },
                KeyHint {
                    keys: "-",
                    label: "up".into(),
                    short: None,
                    rank: 0,
                },
                KeyHint {
                    keys: "o",
                    label: "new".into(),
                    short: None,
                    rank: 1,
                },
                KeyHint {
                    keys: "cw",
                    label: "rename".into(),
                    short: None,
                    rank: 2,
                },
                KeyHint {
                    keys: "dd",
                    label: "trash".into(),
                    short: None,
                    rank: 3,
                },
                KeyHint {
                    keys: "g.",
                    label: "dotfiles".into(),
                    short: None,
                    rank: 4,
                },
            ],
            pending: None,
            right: None,
            position: None,
            recording: false,
        };
        let wide = fit(&row, 80);
        for key in ["enter", "-", "o", "cw", "dd", "g."] {
            assert!(wide.contains(&Piece::Keys(key)), "{wide:?}");
        }
        let compact = fit(&row, 48);
        assert!(cells(&compact) <= 48);
        for key in ["enter", "-", "o"] {
            assert!(compact.contains(&Piece::Keys(key)), "{compact:?}");
        }
        for key in ["cw", "dd", "g."] {
            assert!(!compact.contains(&Piece::Keys(key)), "{compact:?}");
        }
        row.pending = Some("2d".into());
        let tight = fit(&row, 75);
        assert!(cells(&tight) <= 75);
        assert!(tight.contains(&Piece::Name("2d")), "{tight:?}");
        assert!(!tight.contains(&Piece::Keys("g.")), "{tight:?}");
        assert!(tight.contains(&Piece::Keys("dd")), "{tight:?}");
    }
}
