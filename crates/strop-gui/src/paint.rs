use crate::{
    fallback,
    grid::{Geometry, Grid},
    settings::Settings,
};
use gpui::*;
use strop_bridge::{CursorShape, Run};
const ANSI: [u32; 16] = [
    0, 0x800000, 0x008000, 0x808000, 0x000080, 0x800080, 0x008080, 0xc0c0c0, 0x808080, 0xff0000,
    0x00ff00, 0xffff00, 0x0000ff, 0xff00ff, 0x00ffff, 0xffffff,
];
fn color(code: u32, default: u32) -> Hsla {
    let val = match code {
        1..=16 => ANSI[(code - 1) as usize],
        256..=271 => ANSI[(code - 256) as usize],
        272..=487 => {
            let n = code - 272;
            let channel = |v| if v == 0 { 0 } else { 55 + 40 * v };
            channel(n / 36) << 16 | channel(n / 6 % 6) << 8 | channel(n % 6)
        }
        488..=511 => (8 + (code - 488) * 10) * 0x010101,
        0x01000000..=0x01ffffff => code & 0xffffff,
        _ => default,
    };
    rgb(val).into()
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
    (glyph, mods, cells): (&str, u16, u32),
    ink: Hsla,
) -> ShapedLine {
    let mut face = font(settings.font.clone());
    if mods & 1 != 0 {
        face.weight = FontWeight::BOLD
    }
    if mods & 4 != 0 {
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
                if mods & 64 != 0 {
                    std::mem::swap(&mut ink, &mut paper)
                }
                if mods & 2 != 0 {
                    ink = ink.opacity(0.55)
                }
                if !foreground {
                    w.paint_quad(fill(rect, paper));
                    continue;
                }
                if *skip || mods & 128 != 0 {
                    continue;
                }
                if glyph != " " && !glyph.is_empty() {
                    let next_skip = row.get(idx + 1).is_some_and(|r| r.6);
                    let cells = fallback::cells(glyph, *n, next_skip);
                    let line = shape(w, settings, g, (glyph.as_str(), *mods, cells), ink);
                    for i in x..col {
                        line.paint(pos(i, y), h, TextAlign::Left, None, w, cx)
                            .map_err(|e| e.to_string())?;
                    }
                }
                for (bit, top, c) in [
                    (
                        8,
                        rect.bottom() - stroke,
                        if *ul == 0 {
                            ink
                        } else {
                            color(*ul, palette.text)
                        },
                    ),
                    (256, rect.top() + px((g.height / 2) as f32 / g.scale), ink),
                ] {
                    if mods & bit != 0 {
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
                && mods & 128 == 0
                && glyph != " "
                && !glyph.is_empty()
            {
                let line = shape(
                    w,
                    settings,
                    g,
                    (glyph.as_str(), *mods, grid.cells_at(x, y)),
                    rgb(palette.base).into(),
                );
                line.paint(p, h, TextAlign::Left, None, w, cx)
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}
