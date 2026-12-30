//! The laws of `proofs/Draw`, on the shipped functions with fresh inputs.

use proptest::prelude::*;
use strop_core::theme::{Rgb, ThemeId};
use strop_engine::view::clip::width;
use strop_engine::view::keyrow::{fit, fit_notice, Piece, CHIP_CELLS};
use strop_engine::view::tabline::{self, Tab};
use strop_engine::view::{geometry::under_line, CellRect, Chip, ChipTone};
use strop_engine::view::{KeyHint, KeyRow, ViewGeometry};
use strop_engine::world::panes::{Axis, Layout};

/// Chords of narrow, wide and several-cell text.
const KEYS: [&str; 6] = ["a", "esc", "ctrl-space", "界", "alt-界x", "?"];

fn hint() -> impl Strategy<Value = KeyHint> {
    let key = prop::sample::select(&KEYS[..]);
    let short = prop::option::of((key.clone(), key.clone()));
    let rank = prop_oneof![Just(0u8), 0u8..5, Just(u8::MAX)];
    (key, "[a-z界 ]{1,14}", short, rank).prop_map(|(keys, label, short, rank)| KeyHint {
        keys,
        label: label.into(),
        short,
        rank,
    })
}

fn row() -> impl Strategy<Value = KeyRow> {
    let words = || prop::option::of("[a-z界]{1,10}");
    (
        prop::collection::vec(hint(), 0..8),
        prop::option::of(("[a-z界]{1,8}", "[a-z界]{0,8}")),
        words(),
        words(),
        words(),
        any::<bool>(),
    )
        .prop_map(
            |(hints, context, pending, right, position, recording)| KeyRow {
                chip: Chip {
                    label: "MODE",
                    tone: ChipTone::Normal,
                },
                context,
                hints,
                pending,
                right,
                position,
                recording,
            },
        )
}

fn cells(pieces: &[Piece<'_>]) -> usize {
    pieces
        .iter()
        .map(|piece| match *piece {
            Piece::Chip(_, n) | Piece::Gap(n) => n,
            Piece::Name(s) | Piece::Quiet(s) | Piece::Position(s) | Piece::Keys(s) => width(s),
            Piece::Recording => 3,
        })
        .sum()
}

/// Every key is followed by one blank and its own hint's label, same form.
fn whole_chords(pieces: &[Piece<'_>], hints: &[KeyHint]) -> bool {
    pieces.iter().enumerate().all(|(i, piece)| {
        let Piece::Keys(key) = *piece else {
            return true;
        };
        hints.iter().any(|hint| {
            let shows = |k: &str, label: &str| {
                k == key
                    && pieces.get(i + 1) == Some(&Piece::Gap(1))
                    && pieces.get(i + 2) == Some(&Piece::Quiet(label))
            };
            shows(hint.keys, &hint.label) || hint.short.is_some_and(|(k, l)| shows(k, l))
        })
    })
}

fn short_form(hint: &KeyHint) -> (&'static str, &str) {
    hint.short.unwrap_or((hint.keys, hint.label.as_ref()))
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let linear = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let light = |c: Rgb| 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b);
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn window() -> impl Strategy<Value = Layout> {
    Just(Layout::Leaf).prop_recursive(3, 24, 4, |child| {
        (any::<bool>(), prop::collection::vec(child, 2..5)).prop_map(|(row, children)| {
            Layout::Split {
                axis: if row { Axis::Row } else { Axis::Column },
                children,
            }
        })
    })
}

fn inside(a: CellRect, frame: CellRect) -> bool {
    let end = |at: u16, len: u16| u32::from(at) + u32::from(len);
    a.x >= frame.x
        && end(a.x, a.width) <= end(frame.x, frame.width)
        && a.y >= frame.y
        && end(a.y, a.height) <= end(frame.y, frame.height)
}

fn disjoint(a: CellRect, b: CellRect) -> bool {
    let apart = |at: u16, len: u16, other: u16| u32::from(at) + u32::from(len) <= u32::from(other);
    a.width == 0
        || b.width == 0
        || a.height == 0
        || b.height == 0
        || apart(a.x, a.width, b.x)
        || apart(b.x, b.width, a.x)
        || apart(a.y, a.height, b.y)
        || apart(b.y, b.height, a.y)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn a_key_row_fits_whole_chords_and_sheds_optional_parts_first(
        row in row(),
        columns in 0u16..220,
    ) {
        let pieces = fit(&row, columns);
        prop_assert!(cells(&pieces) <= usize::from(columns), "{pieces:?}");
        prop_assert!(whole_chords(&pieces, &row.hints), "{pieces:?}");
        let zero: Vec<_> = row.hints.iter().filter(|hint| hint.rank == 0).collect();
        let mandatory = zero.iter().enumerate().map(|(i, hint)| {
            let (key, label) = short_form(hint);
            (if i == 0 { 2 } else { 3 }) + width(key) + 1 + width(label)
        });
        let mandatory = usize::from(columns).min(CHIP_CELLS) + mandatory.sum::<usize>();
        let shown = pieces.iter().filter(|p| matches!(p, Piece::Keys(_))).count();
        let zero_keys = zero.iter().all(|hint| {
            pieces.contains(&Piece::Keys(hint.keys))
                || pieces.contains(&Piece::Keys(short_form(hint).0))
        });
        if mandatory <= usize::from(columns) {
            prop_assert!(zero_keys && shown >= zero.len(), "{pieces:?}");
        }
        // once a rank-zero chord is missing, nothing optional is left
        if shown < zero.len() {
            prop_assert!(pieces.iter().all(|p| !matches!(
                p,
                Piece::Name(_) | Piece::Position(_) | Piece::Recording
            )), "{pieces:?}");
        }
    }

    #[test]
    fn a_notice_keeps_its_edge_blank(
        hints in prop::collection::vec(hint(), 0..6),
        right in prop::option::of("[a-z界]{1,10}"),
        room in 0usize..120,
    ) {
        let pieces = fit_notice(&hints, right.as_deref(), room);
        prop_assert!(cells(&pieces) <= room.saturating_sub(1), "{pieces:?}");
        prop_assert!(whole_chords(&pieces, &hints), "{pieces:?}");
    }

    /// Over the runs the painter draws and the mouse reads, not the fit alone.
    #[test]
    fn the_tab_row_shows_the_current_tab_in_a_window(
        tabs in prop::collection::vec(("[a-z界.]{0,30}", 0usize..12, any::<bool>()), 1..14),
        current in 0usize..14,
        columns in 0usize..220,
    ) {
        let tabs: Vec<Tab> = tabs
            .into_iter()
            .enumerate()
            .map(|(i, (name, more, unsaved))| Tab::new((i + 1).to_string(), name, more, unsaved))
            .collect();
        let current = current % tabs.len();
        let fit = tabline::fit(&tabs, current, columns);
        prop_assert!(fit.first <= current && current < fit.end && fit.end <= tabs.len());
        let runs = tabline::runs(&tabs, current, columns);
        let shown: std::collections::BTreeSet<_> = runs.iter().filter_map(|run| run.tab).collect();
        prop_assert_eq!(shown, (fit.first..fit.end).collect());
        let used: usize = runs.iter().map(|run| width(&run.text)).sum();
        prop_assert!(
            used <= columns || (fit.first, fit.end) == (current, current + 1),
            "{used} > {columns}: {runs:?}"
        );
    }

    #[test]
    fn a_card_stays_in_its_pane_and_off_its_line(
        (x, y, pane_width, height) in any::<(u16, u16, u16, u16)>(),
        (line, column, columns, rows) in any::<(u16, u16, u16, u16)>(),
    ) {
        let pane = CellRect::new(x, y, pane_width, height);
        let card = under_line(line, column, ViewGeometry { columns, rows }, pane);
        prop_assert!(inside(card, pane), "{card:?} in {pane:?}");
        prop_assert!(card.width <= columns && card.height <= rows.min(height / 2));
        prop_assert!(
            card.height == 0
                || u32::from(card.y) + u32::from(card.height) <= u32::from(line)
                || line < card.y,
            "{card:?} covers {line}"
        );
    }

    #[test]
    fn panes_and_dividers_never_share_a_cell(
        tree in window(),
        (width, height) in (0u16..600, 0u16..200),
    ) {
        let area = CellRect::new(3, 1, width, height);
        let canvas = CellRect::new(3, 1, width, height.saturating_sub(1));
        let placed = tree.place(area);
        for &part in placed.panes.iter().chain(&placed.dividers) {
            prop_assert!(inside(part, canvas), "{part:?} outside {canvas:?}");
        }
        for (i, &pane) in placed.panes.iter().enumerate() {
            for &other in placed.panes.iter().skip(i + 1).chain(&placed.dividers) {
                prop_assert!(disjoint(pane, other), "{pane:?} overlaps {other:?}");
            }
        }
    }

    #[test]
    fn painted_ink_is_legible_on_every_plane(
        theme in prop::sample::select(&ThemeId::ALL[..]),
        (r, g, b) in any::<(u8, u8, u8)>(),
    ) {
        let theme = theme.palette();
        let bg = theme.bg;
        for plane in [
            bg.base, bg.surface, bg.raised, bg.cursorline, bg.selection, bg.preview, bg.flash,
            bg.pair, bg.diff_add, bg.diff_del, bg.diff_add_strong, bg.diff_del_strong,
        ] {
            let painted = theme.readable(Rgb { r, g, b }, plane);
            prop_assert!(contrast(painted, plane) >= 4.5, "{painted:?} on {plane:?}");
        }
    }
}
