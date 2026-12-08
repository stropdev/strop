use gpui::*;
use serde::Deserialize;
#[derive(Deserialize)]
struct Run(usize, String, u32, u32, u32, u16, bool);
#[derive(Deserialize)]
pub struct Frame {
    columns: usize,
    rows: usize,
    cursor: Option<[usize; 2]>,
    cells: Vec<Vec<Run>>,
}
impl Frame {
    pub fn load(json: &str) -> Self {
        let frame: Self = serde_json::from_str(json).unwrap();
        assert_eq!(frame.cells.len(), frame.rows);
        assert!(
            frame
                .cells
                .iter()
                .all(|row| row.iter().map(|r| r.0).sum::<usize>() == frame.columns)
        );
        frame
    }
}
pub const FRAMES: [&str; 5] = [
    include_str!("../frames/code.json"),
    include_str!("../frames/files.json"),
    include_str!("../frames/split.json"),
    include_str!("../frames/cmdline.json"),
    include_str!("../frames/dense.json"),
];
fn color(code: u32, default: u32) -> Hsla {
    // All non-default colours in these strop fixtures are truecolour.
    assert!(code == 0 || code >> 24 == 1);
    rgb(if code == 0 { default } else { code & 0xffffff }).into()
}
pub fn paint(frame: &Frame, b: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
    let scale = w.scale_factor();
    let snapped = |coord: f32| px((coord * scale).round() / scale);
    let cell =
        |x: usize, y: usize| b.origin + point(snapped(9. * x as f32), snapped(19. * y as f32));
    // Two passes: painting the trailing cell background must not erase a wide glyph.
    for foreground in [false, true] {
        for (y, row) in frame.cells.iter().enumerate() {
            if cell(0, y).y >= b.bottom() {
                break;
            }
            let mut x = 0;
            for Run(n, glyph, fg, bg, ul, mods, skip) in row {
                if cell(x, y).x >= b.right() {
                    break;
                }
                let bounds = Bounds::from_corners(cell(x, y), cell(x + n, y + 1));
                if !foreground {
                    w.paint_quad(fill(bounds, color(*bg, 0x151820)));
                } else if !skip && glyph != " " {
                    let mut face = font("Consolas");
                    if mods & 1 != 0 {
                        face.weight = FontWeight::BOLD;
                    }
                    if mods & 4 != 0 {
                        face.style = FontStyle::Italic;
                    }
                    let run = TextRun {
                        len: glyph.len(),
                        font: face,
                        color: color(*fg, 0xe7e7e7),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let line =
                        w.text_system()
                            .shape_line(glyph.clone().into(), px(15.), &[run], None);
                    for col in x..x + n {
                        line.paint(cell(col, y), snapped(19.), TextAlign::Left, None, w, cx)
                            .unwrap();
                    }
                }
                if foreground && mods & 8 != 0 {
                    w.paint_quad(fill(
                        Bounds::from_corners(
                            point(bounds.left(), bounds.bottom() - px(1. / scale)),
                            bounds.bottom_right(),
                        ),
                        color(if *ul == 0 { *fg } else { *ul }, 0xe7e7e7),
                    ));
                }
                x += n;
            }
        }
    }
    if let Some([x, y]) = frame.cursor {
        let origin = cell(x, y);
        w.paint_quad(fill(
            Bounds::new(origin, size(snapped(2.), snapped(19.))),
            rgb(0xffc664),
        ));
    }
}
