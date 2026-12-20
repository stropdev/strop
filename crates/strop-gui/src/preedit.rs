//! The preedit overlay: the composition string drawn at the cursor cell, underlined,
//! on the editor's own colours, and clipped to the window. It is client state only.
use crate::{
    grid::{Geometry, Grid},
    settings::Settings,
};
use gpui::*;
use unicode_width::UnicodeWidthChar;

/// The preedit as (text, cells) clusters: a zero-width scalar joins the one before it.
fn clusters(preedit: &str) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = Vec::new();
    for c in preedit.chars() {
        match (c.width(), out.last_mut()) {
            (Some(0) | None, Some((text, _))) => text.push(c),
            (width, _) => out.push((c.to_string(), width.unwrap_or(1).max(1) as u32)),
        }
    }
    out
}
pub fn draw(
    preedit: &str,
    grid: &Grid,
    g: Geometry,
    b: Bounds<Pixels>,
    settings: &Settings,
    w: &mut Window,
    cx: &mut App,
) -> Result<(), String> {
    let Some(((x, y), _)) = grid.cursor else {
        return Ok(());
    };
    let palette = grid.palette();
    let at = |col: u32| {
        b.origin
            + point(
                px((col * g.width) as f32 / g.scale),
                px((u32::from(y) * g.height) as f32 / g.scale),
            )
    };
    let h = px(g.height as f32 / g.scale);
    let stroke = px(1. / g.scale);
    let mut col = u32::from(x);
    for (glyph, cells) in clusters(preedit) {
        if at(col).x >= b.right() {
            break;
        }
        let rect = Bounds::from_corners(at(col), at(col + cells) + point(px(0.), h));
        let rect = rect.intersect(&b);
        w.paint_quad(fill(rect, rgb(palette.base)));
        let run = TextRun {
            len: glyph.len(),
            font: font(settings.font.clone()),
            color: rgb(palette.text).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = w
            .text_system()
            .shape_line(glyph.into(), px(settings.font_size), &[run], None);
        w.with_content_mask(Some(ContentMask { bounds: b }), |w| {
            line.paint(at(col), h, TextAlign::Left, None, w, cx)
        })
        .map_err(|e| e.to_string())?;
        w.paint_quad(fill(
            Bounds::new(
                point(rect.left(), rect.bottom() - stroke),
                size(rect.size.width, stroke),
            ),
            rgb(palette.text),
        ));
        col += cells;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::clusters;

    #[test]
    fn wide_and_combining_scalars_take_their_cells() {
        let got = clusters("a\u{4e16}e\u{301}");
        assert_eq!(
            got,
            [
                ("a".into(), 1),
                ("\u{4e16}".into(), 2),
                ("e\u{301}".into(), 1)
            ]
        );
        assert_eq!(clusters("\u{301}"), [("\u{301}".into(), 1)]);
    }
}
