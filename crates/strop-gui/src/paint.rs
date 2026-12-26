use crate::{
    fallback,
    grid::{Geometry, Grid},
    settings::Settings,
};
use gpui::*;
use strop_bridge::cell::{Color as CellColor, Style as CellStyle, Underline};
use strop_bridge::{CursorShape, Run};

const ANSI: [u32; 16] = [
    0, 0x800000, 0x008000, 0x808000, 0x000080, 0x800080, 0x008080, 0xc0c0c0, 0x808080, 0xff0000,
    0x00ff00, 0xffff00, 0x0000ff, 0xff00ff, 0x00ffff, 0xffffff,
];

fn indexed(index: u8) -> u32 {
    match index {
        0..=15 => ANSI[usize::from(index)],
        16..=231 => {
            let n = u32::from(index) - 16;
            let channel = |v| if v == 0 { 0 } else { 55 + 40 * v };
            channel(n / 36) << 16 | channel(n / 6 % 6) << 8 | channel(n % 6)
        }
        232..=255 => (8 + (u32::from(index) - 232) * 10) * 0x010101,
    }
}

fn color(code: u32, default: u32) -> Hsla {
    let val = match CellColor::decode(code) {
        Some(CellColor::Named(name)) => ANSI[usize::from(name) - 1],
        Some(CellColor::Indexed(index)) => indexed(index),
        Some(CellColor::Rgb(r, g, b)) => u32::from_be_bytes([0, r, g, b]),
        Some(CellColor::Default) | None => default,
    };
    rgb(val).into()
}

fn underline_ink(code: u32, ink: Hsla, text: u32) -> Hsla {
    if code == CellColor::Default.encode() {
        ink
    } else {
        color(code, text)
    }
}

pub fn geometry(settings: &Settings, w: &Window) -> Result<Geometry, String> {
    let ts = w.text_system();
    let face = ts.resolve_font(&font(settings.font.clone()));
    let size = px(settings.font_size);
    let advance = ts.em_advance(face, size).map_err(|e| e.to_string())?;
    let height = f32::from(ts.ascent(face, size)).abs() + f32::from(ts.descent(face, size)).abs();
    Ok(Geometry::new(advance.into(), height, w.scale_factor()))
}
/// A cell's glyph shaped in `ink`, bold and italic from the cell's modifiers. A glyph wider
/// than the `cells` strop gave it (typically one a fallback font drew) is shaped smaller so it
/// stays inside them; the grid never moves for it.
fn shape(
    w: &Window,
    settings: &Settings,
    g: Geometry,
    (glyph, style, cells): (&str, CellStyle, u32),
    ink: Hsla,
) -> ShapedLine {
    let mut face = font(settings.font.clone());
    if style.bold {
        face.weight = FontWeight::BOLD
    }
    if style.italic {
        face.style = FontStyle::Italic
    }
    let run = TextRun {
        len: glyph.len(),
        font: face,
        color: ink,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let text: SharedString = glyph.to_owned().into();
    let at = |size: f32| {
        w.text_system()
            .shape_line(text.clone(), px(size), std::slice::from_ref(&run), None)
    };
    let line = at(settings.font_size);
    let span = (g.width * cells) as f32 / g.scale;
    let factor = fallback::fit(line.width.into(), span, 1. / g.scale);
    if factor < 1. {
        at(settings.font_size * factor)
    } else {
        line
    }
}
pub fn draw(
    grid: &Grid,
    g: Geometry,
    b: Bounds<Pixels>,
    settings: &Settings,
    blink: bool,
    w: &mut Window,
    cx: &mut App,
) -> Result<(), String> {
    let pos = |x: u32, y: u32| {
        b.origin
            + point(
                px((x * g.width) as f32 / g.scale),
                px((y * g.height) as f32 / g.scale),
            )
    };
    let h = px(g.height as f32 / g.scale);
    let stroke = px(1. / g.scale);
    let palette = grid.palette();
    w.paint_quad(fill(b, rgb(palette.base)));
    // Paint all backgrounds before glyphs: the trailing cell must not erase CJK or emoji.
    for foreground in [false, true] {
        for (y, row) in grid.rows.iter().enumerate() {
            let y = y as u32;
            if pos(0, y).y >= b.bottom() {
                break;
            }
            let mut col = 0;
            for (idx, Run(n, glyph, fg, bg, ul, mods, skip)) in row.iter().enumerate() {
                let x = col;
                col += u32::from(*n);
                if pos(x, y).x >= b.right() {
                    break;
                }
                let rect = Bounds::from_corners(pos(x, y), pos(col, y + 1));
                let (mut ink, mut paper) = (color(*fg, palette.text), color(*bg, palette.base));
                let style = CellStyle::decode(*mods);
                if style.reverse {
                    std::mem::swap(&mut ink, &mut paper)
                }
                if style.dim {
                    ink = ink.opacity(0.55)
                }
                if !foreground {
                    w.paint_quad(fill(rect, paper));
                    continue;
                }
                if *skip || style.hidden {
                    continue;
                }
                if glyph != " " && !glyph.is_empty() {
                    let next_skip = row.get(idx + 1).is_some_and(|r| r.6);
                    let cells = fallback::cells(glyph, *n, next_skip);
                    let line = shape(w, settings, g, (glyph.as_str(), style, cells), ink);
                    for i in x..col {
                        line.paint(pos(i, y), h, TextAlign::Left, None, w, cx)
                            .map_err(|e| e.to_string())?;
                    }
                }
                for (enabled, top, c) in [
                    (
                        style.underline == Underline::Single,
                        rect.bottom() - stroke,
                        underline_ink(*ul, ink, palette.text),
                    ),
                    (
                        style.crossed_out,
                        rect.top() + px((g.height / 2) as f32 / g.scale),
                        ink,
                    ),
                ] {
                    if enabled {
                        w.paint_quad(fill(
                            Bounds::new(point(rect.left(), top), size(rect.size.width, stroke)),
                            c,
                        ));
                    }
                }
            }
        }
    }
    if let Some(((x, y), style)) = grid.cursor
        && (!style.blinking || blink)
    {
        let p = pos(x.into(), y.into());
        let width = px((g.width * grid.cells_at(x, y)) as f32 / g.scale);
        let rect = match style.shape {
            CursorShape::Block => Bounds::new(p, size(width, h)),
            CursorShape::Bar => Bounds::new(p, size(stroke * 2., h)),
            CursorShape::Underline => {
                Bounds::new(p + point(px(0.), h - stroke * 2.), size(width, stroke * 2.))
            }
        };
        w.paint_quad(fill(rect, rgb(palette.cursor)));
        if style.shape == CursorShape::Block {
            // The glyph under the block is drawn in the theme's base so it stays legible.
            if let Some(Run(_, glyph, _, _, _, mods, skip)) = grid.run_at(x, y)
                && !*skip
                && glyph != " "
                && !glyph.is_empty()
            {
                let style = CellStyle::decode(*mods);
                if style.hidden {
                    return Ok(());
                }
                let line = shape(
                    w,
                    settings,
                    g,
                    (glyph.as_str(), style, grid.cells_at(x, y)),
                    rgb(palette.base).into(),
                );
                line.paint(p, h, TextAlign::Left, None, w, cx)
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CellColor, color, indexed, underline_ink};
    use gpui::{Hsla, rgb};

    #[test]
    fn color_codes_select_the_same_ansi_cube_and_grayscale_entries() {
        for index in 0..16 {
            let named = CellColor::Named(index + 1);
            assert_eq!(
                color(named.encode(), 0),
                color(CellColor::Indexed(index).encode(), 0)
            );
        }
        for (index, value) in [
            (0, 0),
            (1, 0x800000),
            (15, 0xffffff),
            (16, 0),
            (17, 0x00005f),
            (22, 0x005f00),
            (52, 0x5f0000),
            (231, 0xffffff),
            (232, 0x080808),
            (255, 0xeeeeee),
        ] {
            assert_eq!(indexed(index), value);
        }
        assert_eq!(
            color(CellColor::Rgb(1, 2, 3).encode(), 0),
            Hsla::from(rgb(0x010203))
        );
    }

    #[test]
    fn default_underline_inherits_resolved_ink_but_invalid_codes_use_theme_text() {
        let ink = Hsla::from(rgb(0x123456)).opacity(0.55);
        let text = 0xabcdef;
        let default = CellColor::Default.encode();
        assert_eq!(color(default, text), Hsla::from(rgb(text)));
        assert_eq!(underline_ink(default, ink, text), ink);
        assert_eq!(underline_ink(u32::MAX, ink, text), Hsla::from(rgb(text)));
        assert_eq!(
            underline_ink(CellColor::Named(2).encode(), ink, text),
            Hsla::from(rgb(0x800000))
        );
    }
}
