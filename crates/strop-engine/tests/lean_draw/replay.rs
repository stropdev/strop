//! Every record of the models' vectors, through the shipped function.

use std::borrow::Cow;

use strop_core::theme::{Backgrounds, Rgb, Syntax, Theme, ThemeId};
use strop_engine::view::keyrow::{fit, fit_notice, Piece};
use strop_engine::view::{geometry::under_line, tabline_fit, CellRect, Chip, ChipTone};
use strop_engine::view::{KeyHint, KeyRow, ViewGeometry};
use strop_engine::world::panes::{Axis, Layout};

const VECTORS: &str = include_str!("../draw-vectors.txt");

/// The inputs and the model's answer of every record of `kind`.
fn records(kind: &str) -> Vec<(Vec<&'static str>, &'static str)> {
    let found: Vec<_> = VECTORS
        .lines()
        .filter_map(|line| line.strip_prefix(kind)?.strip_prefix(' '))
        .map(|rest| {
            let (inputs, answer) = rest.split_once(" = ").unwrap_or((rest, ""));
            (inputs.split(' ').collect(), answer)
        })
        .collect();
    assert!(!found.is_empty(), "no {kind} record in draw-vectors.txt");
    found
}

fn number<T: std::str::FromStr>(text: &str) -> T {
    match text.parse() {
        Ok(value) => value,
        Err(_) => panic!("not a number in draw-vectors.txt: {text:?}"),
    }
}

fn optional(text: &str) -> Option<usize> {
    (text != "-").then(|| number(text))
}

/// `width` copies of one letter; the models name each text the same way.
fn text(letter: char, width: usize) -> String {
    std::iter::repeat_n(letter, width).collect()
}

/// Hint keys are `&'static str` in the editor, so the test's are too.
const FULL: [&str; 8] = [
    "aaaaaaaaaaaaaaaa",
    "bbbbbbbbbbbbbbbb",
    "cccccccccccccccc",
    "dddddddddddddddd",
    "eeeeeeeeeeeeeeee",
    "ffffffffffffffff",
    "gggggggggggggggg",
    "hhhhhhhhhhhhhhhh",
];
const SHORT: [&str; 8] = [
    "ssssssssssssssss",
    "tttttttttttttttt",
    "uuuuuuuuuuuuuuuu",
    "vvvvvvvvvvvvvvvv",
    "wwwwwwwwwwwwwwww",
    "xxxxxxxxxxxxxxxx",
    "yyyyyyyyyyyyyyyy",
    "zzzzzzzzzzzzzzzz",
];

fn hints(field: &str) -> Vec<KeyHint> {
    if field == "-" {
        return Vec::new();
    }
    field
        .split(';')
        .enumerate()
        .map(|(i, hint)| {
            let parts: Vec<_> = hint.split(',').collect();
            let [key, label, short, rank] = parts[..] else {
                panic!("a hint has four fields: {hint:?}");
            };
            KeyHint {
                keys: &FULL[i][..number(key)],
                label: Cow::Borrowed(&FULL[i][..number(label)]),
                short: short
                    .split_once('/')
                    .map(|(k, l)| (&SHORT[i][..number(k)], &SHORT[i][..number(l)])),
                rank: number(rank),
            }
        })
        .collect()
}

fn pieces(pieces: &[Piece<'_>]) -> String {
    let word = |s: &str| format!("{}{}", s.chars().next().unwrap_or('?'), s.len());
    pieces
        .iter()
        .map(|piece| match *piece {
            Piece::Chip(_, n) => format!("C{n}"),
            Piece::Gap(n) => format!("_{n}"),
            Piece::Name(s) | Piece::Quiet(s) | Piece::Position(s) | Piece::Keys(s) => word(s),
            Piece::Recording => "!".to_owned(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn key_rows_match_the_model() {
    for (inputs, answer) in records("keyrow") {
        let [columns, hint_field, context, pending, right, position, recording] = inputs[..] else {
            panic!("a key row has seven inputs: {inputs:?}");
        };
        let row = KeyRow {
            chip: Chip {
                label: "MODE",
                tone: ChipTone::Normal,
            },
            context: context
                .split_once('/')
                .map(|(n, d)| (text('N', number(n)), text('D', number(d)))),
            hints: hints(hint_field),
            pending: optional(pending).map(|w| text('G', w)),
            right: optional(right).map(|w| text('R', w)),
            position: optional(position).map(|w| text('P', w)),
            recording: number(recording),
        };
        assert_eq!(pieces(&fit(&row, number(columns))), answer, "{inputs:?}");
    }
}

#[test]
fn notices_match_the_model() {
    for (inputs, answer) in records("notice") {
        let [cells, hint_field, right] = inputs[..] else {
            panic!("a notice has three inputs: {inputs:?}");
        };
        let hints = hints(hint_field);
        let right = optional(right).map(|w| text('R', w));
        let row = fit_notice(&hints, right.as_deref(), number(cells));
        assert_eq!(pieces(&row), answer, "{inputs:?}");
    }
}

#[test]
fn tab_lines_match_the_model() {
    for (inputs, answer) in records("tabline") {
        let [current, columns, field] = inputs[..] else {
            panic!("a tab line has three inputs: {inputs:?}");
        };
        let labels: Vec<_> = field
            .split(';')
            .filter_map(|label| label.split_once(','))
            .map(|(base, name)| tabline_fit::Label {
                base: number(base),
                name: number(name),
            })
            .collect();
        let fit = tabline_fit::fit(&labels, number(current), number(columns));
        let cap = match fit.cap {
            usize::MAX => "-".to_owned(),
            cap => cap.to_string(),
        };
        let real = format!("{} {} {cap} {}", fit.first, fit.end, fit.short);
        assert_eq!(real, answer, "{inputs:?}");
    }
}

fn rect(field: &str) -> CellRect {
    let parts: Vec<u16> = field.split(',').map(number).collect();
    let [x, y, width, height] = parts[..] else {
        panic!("a rect has four fields: {field:?}");
    };
    CellRect::new(x, y, width, height)
}

fn rects(list: &[CellRect]) -> String {
    if list.is_empty() {
        return "-".to_owned();
    }
    list.iter()
        .map(|r| format!("{},{},{},{}", r.x, r.y, r.width, r.height))
        .collect::<Vec<_>>()
        .join(";")
}

#[test]
fn cards_match_the_model() {
    for (inputs, answer) in records("card") {
        let [line, column, columns, rows, pane] = inputs[..] else {
            panic!("a card has five inputs: {inputs:?}");
        };
        let wanted = ViewGeometry {
            columns: number(columns),
            rows: number(rows),
        };
        let card = under_line(number(line), number(column), wanted, rect(pane));
        assert_eq!(rects(&[card]), answer, "{inputs:?}");
    }
}

fn tree(text: &mut std::str::Chars<'_>, head: char) -> Layout {
    let axis = match head {
        'L' => return Layout::Leaf,
        'R' => Axis::Row,
        'C' => Axis::Column,
        other => panic!("not a window tree: {other:?}"),
    };
    assert_eq!(text.next(), Some('('));
    let mut children = Vec::new();
    while let Some(next) = text.next().filter(|&next| next != ')') {
        children.push(tree(text, next));
    }
    Layout::Split { axis, children }
}

#[test]
fn window_layouts_match_the_model() {
    for (inputs, answer) in records("layout") {
        let [shape, area] = inputs[..] else {
            panic!("a layout has two inputs: {inputs:?}");
        };
        let mut chars = shape.chars();
        let head = chars.next().unwrap_or('?');
        let placed = tree(&mut chars, head).place(rect(area));
        let real = format!("{} {}", rects(&placed.panes), rects(&placed.dividers));
        assert_eq!(real, answer, "{inputs:?}");
    }
}

/// Every colour the model's obligations read, in its order. The patterns name
/// every field of the planes and syntax inks, so a new one cannot be missed.
fn colours(theme: &Theme) -> Vec<Rgb> {
    let Backgrounds {
        base,
        surface,
        raised,
        cursorline,
        selection,
        preview,
        flash,
        pair,
        diff_add,
        diff_del,
        diff_add_strong,
        diff_del_strong,
    } = theme.bg;
    let Syntax {
        keyword,
        function,
        r#type,
        string,
        number,
        constant,
        attribute,
        operator,
        punctuation,
        comment,
        variable,
        property,
        namespace,
        heading,
        link,
        code,
    } = theme.syn;
    let fg = theme.fg;
    vec![
        base,
        surface,
        raised,
        cursorline,
        selection,
        preview,
        flash,
        pair,
        diff_add,
        diff_del,
        diff_add_strong,
        diff_del_strong,
        fg.text,
        fg.secondary,
        fg.muted,
        theme.accent,
        comment,
        keyword,
        function,
        r#type,
        string,
        number,
        constant,
        attribute,
        operator,
        punctuation,
        comment,
        variable,
        property,
        namespace,
        heading,
        link,
        code,
    ]
}

fn packed(c: Rgb) -> u32 {
    u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b)
}

fn unpacked(value: &str) -> Rgb {
    let value: u32 = number(value);
    let [_, r, g, b] = value.to_be_bytes();
    Rgb { r, g, b }
}

#[test]
fn the_audited_palettes_are_the_shipped_ones() {
    let mut audited = Vec::new();
    for (inputs, _) in records("palette") {
        let id = ThemeId::from_name(inputs[0]);
        let id = id.unwrap_or_else(|| panic!("no theme named {}", inputs[0]));
        let shipped: Vec<u32> = colours(id.palette()).into_iter().map(packed).collect();
        let model: Vec<u32> = inputs[1..].iter().map(|v| number(v)).collect();
        assert_eq!(model, shipped, "{}", id.name());
        audited.push(id);
    }
    assert_eq!(audited, ThemeId::ALL);
}

#[test]
fn readable_matches_the_model() {
    for (inputs, answer) in records("readable") {
        let [ink, plane, primary] = inputs[..] else {
            panic!("readable has three inputs: {inputs:?}");
        };
        let mut theme = *ThemeId::Copper.palette();
        theme.fg.text = unpacked(primary);
        let painted = theme.readable(unpacked(ink), unpacked(plane));
        assert_eq!(painted, unpacked(answer), "{inputs:?}");
    }
}
