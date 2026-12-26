//! Check the window's contrast-test inputs and startup colours against the live
//! registry without linking its separate workspace into the editor (#994, #1031).

use std::collections::BTreeSet;

use strop_core::theme::{Rgb, ThemeId};

const PALETTE: &str = include_str!("../../strop-gui/src/palette.rs");

// Keep the declaration and every nonblank line up to the closing delimiter.
fn palette_block(prefix: &str, end: &str) -> (&'static str, Vec<(usize, &'static str)>) {
    let mut lines = (1..).zip(PALETTE.lines().map(str::trim));
    let (_, header) = lines
        .find(|(_, line)| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("palette.rs: missing `{prefix}`"));
    assert!(
        !lines.clone().any(|(_, line)| line.starts_with(prefix)),
        "palette.rs: duplicate `{prefix}` declaration"
    );
    let mut rows = Vec::new();
    for (number, line) in lines {
        if line == end {
            return (header, rows);
        }
        if !line.is_empty() {
            rows.push((number, line));
        }
    }
    panic!("palette.rs: missing `{end}` after `{header}`");
}

fn parse_rgb(literal: &str) -> Option<u32> {
    let hex = literal.trim().strip_prefix("0x")?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

fn parse_row(line: &str) -> Option<(&str, u32, u32)> {
    let tuple = line.strip_prefix('(')?.strip_suffix("),")?;
    let mut fields = tuple.split(',').map(str::trim);
    let name = fields.next()?.strip_prefix('"')?.strip_suffix('"')?;
    let base = parse_rgb(fields.next()?)?;
    let text = parse_rgb(fields.next()?)?;
    if name.is_empty() || name.contains('"') || fields.next().is_some() {
        return None;
    }
    Some((name, base, text))
}

fn packed(rgb: Rgb) -> u32 {
    u32::from_be_bytes([0, rgb.r, rgb.g, rgb.b])
}

#[test]
fn gui_themes_match_the_core_registry() {
    let (header, rows) = palette_block("const THEMES:", "];");
    let mut errors = Vec::new();
    let mut seen = BTreeSet::new();
    let count = ThemeId::ALL.len();
    let expected = format!("const THEMES: [(&str, u32, u32); {count}] = [");
    if header != expected {
        errors.push(format!("expected `{expected}`, found `{header}`"));
    }
    if rows.len() != count {
        errors.push(format!("expected {count} rows, found {}", rows.len()));
    }
    for (number, line) in rows {
        let Some((name, base, text)) = parse_row(line) else {
            errors.push(format!(
                "line {number}: malformed row `{line}`; expected (\"name\", 0xRRGGBB, 0xRRGGBB),"
            ));
            continue;
        };
        if !seen.insert(name) {
            errors.push(format!("line {number}: duplicate theme `{name}`"));
        }
        let Some(id) = ThemeId::ALL.into_iter().find(|id| id.name() == name) else {
            errors.push(format!("line {number}: extra theme `{name}`"));
            continue;
        };
        let theme = id.palette();
        for (field, actual, rgb) in [("base", base, theme.bg.base), ("text", text, theme.fg.text)] {
            let expected = packed(rgb);
            if actual != expected {
                errors.push(format!(
                    "line {number}: {name} {field}: GUI 0x{actual:06x}, core 0x{expected:06x}"
                ));
            }
        }
    }
    for id in ThemeId::ALL {
        if !seen.contains(id.name()) {
            errors.push(format!("missing theme `{}`", id.name()));
        }
    }
    assert!(
        errors.is_empty(),
        "strop-gui/src/palette.rs THEMES:\n{}",
        errors.join("\n")
    );
}

#[test]
fn gui_fallback_matches_the_core_default() {
    let (header, rows) = palette_block("pub const FALLBACK:", "};");
    assert_eq!(header, "pub const FALLBACK: Palette = Palette {");
    let id = ThemeId::default();
    let theme = id.palette();
    let expected = [
        ("base", theme.bg.base),
        ("text", theme.fg.text),
        ("cursor", theme.fg.text),
    ];
    assert_eq!(rows.len(), expected.len(), "unexpected FALLBACK: {rows:?}");
    for (field, rgb) in expected {
        let actual = rows.iter().find_map(|(_, line)| {
            let (key, value) = line.strip_suffix(',')?.split_once(':')?;
            (key == field).then_some(value)
        });
        let value = actual.and_then(parse_rgb).unwrap_or_else(|| {
            panic!("palette.rs: missing or malformed FALLBACK {field}: {rows:?}")
        });
        let expected = packed(rgb);
        assert_eq!(
            value,
            expected,
            "FALLBACK {field}: GUI 0x{value:06x}, core {} 0x{expected:06x}",
            id.name()
        );
    }
}
