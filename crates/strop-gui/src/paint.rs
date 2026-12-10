use crate::{
    grid::{Geometry, Grid},
    settings::Settings,
};
use gpui::*;
use strop_bridge::{CursorShape, Run};
const BG: u32 = 0x15171c;
const FG: u32 = 0xe6e1d6;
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
    w.paint_quad(fill(b, rgb(BG)));
    // Paint all backgrounds before glyphs: the trailing cell must not erase CJK or emoji.
    for foreground in [false, true] {
        for (y, row) in grid.rows.iter().enumerate() {
            let y = y as u32;
            if pos(0, y).y >= b.bottom() {
                break;
            }
            let mut col = 0;
            for Run(n, glyph, fg, bg, ul, mods, skip) in row {
                let x = col;
                col += u32::from(*n);
                if pos(x, y).x >= b.right() {
                    break;
                }
                let rect = Bounds::from_corners(pos(x, y), pos(col, y + 1));
                let (mut ink, mut paper) = (color(*fg, FG), color(*bg, BG));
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
                    let line = w.text_system().shape_line(
                        glyph.clone().into(),
                        px(settings.font_size),
                        &[run],
                        None,
                    );
                    for i in x..col {
                        line.paint(pos(i, y), h, TextAlign::Left, None, w, cx)
                            .map_err(|e| e.to_string())?;
                    }
                }
                for (bit, top, c) in [
                    (
                        8,
                        rect.bottom() - stroke,
                        if *ul == 0 { ink } else { color(*ul, FG) },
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
        w.paint_quad(fill(rect, rgba(0xe8a848ae)));
    }
    Ok(())
}
