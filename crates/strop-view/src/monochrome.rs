//! A painted frame without its colours (`NO_COLOR`, #1206). Where a plane
//! alone said something, a text attribute says it: what an operator will act
//! on and every extra cursor are reversed, a match or a changed word is
//! underlined. Planes are found by their exact palette colour, so a frame
//! painted by a server on another host reads the same.
use ratatui::buffer::{Buffer, Cell};
use ratatui::style::{Color, Modifier};
use strop_core::theme::ThemeId;

use crate::style::Tokens;

/// What a plane says without its colour.
fn mark(t: &Tokens, cell: &Cell) -> Option<Modifier> {
    // the fill after a row's text is inked in its own plane: nothing to mark
    if cell.fg == cell.bg {
        return None;
    }
    if [t.selection, t.preview, t.flash].contains(&cell.bg) {
        return Some(Modifier::REVERSED);
    }
    // underlined too: an extra cursor may stand inside a reversed selection
    if (cell.fg, cell.bg) == (t.base, t.text) {
        return Some(Modifier::REVERSED | Modifier::UNDERLINED);
    }
    [
        t.pair,
        t.diag.warning,
        t.diff.add_strong_bg,
        t.diff.del_strong_bg,
    ]
    .contains(&cell.bg)
    .then_some(Modifier::UNDERLINED)
}

/// Take every colour off `grid`, leaving a mark where a plane carried meaning.
pub fn drop_colours(grid: &mut Buffer) {
    let palettes = ThemeId::ALL.map(Tokens::new);
    for cell in &mut grid.content {
        if let Some(mark) = palettes.iter().find_map(|t| mark(t, cell)) {
            cell.modifier |= mark;
        }
        cell.fg = Color::Reset;
        cell.bg = Color::Reset;
        cell.underline_color = Color::Reset;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    /// The mark left on one cell painted `fg` on `bg`.
    fn left(fg: Color, bg: Color) -> Modifier {
        let mut grid = Buffer::empty(Rect::new(0, 0, 1, 1));
        grid[(0, 0)].set_char('x').set_fg(fg).set_bg(bg);
        drop_colours(&mut grid);
        let cell = &grid[(0, 0)];
        assert_eq!((cell.fg, cell.bg), (Color::Reset, Color::Reset));
        cell.modifier
    }

    #[test]
    fn a_plane_that_carries_meaning_leaves_a_mark_in_every_palette() {
        for id in ThemeId::ALL {
            let t = Tokens::new(id);
            for plane in [t.selection, t.preview, t.flash] {
                assert_eq!(left(t.text, plane), Modifier::REVERSED, "{id:?}");
            }
            for plane in [
                t.pair,
                t.diag.warning,
                t.diff.add_strong_bg,
                t.diff.del_strong_bg,
            ] {
                assert_eq!(left(t.text, plane), Modifier::UNDERLINED, "{id:?}");
                assert_eq!(left(plane, plane), Modifier::empty(), "{id:?}: a fill");
            }
            assert_eq!(
                left(t.base, t.text),
                Modifier::REVERSED | Modifier::UNDERLINED,
                "{id:?}: an extra cursor"
            );
        }
    }

    /// No palette's quiet plane is another palette's marked one.
    #[test]
    fn a_plane_that_only_groups_leaves_none() {
        for id in ThemeId::ALL {
            let t = Tokens::new(id);
            for plane in [
                t.base,
                t.surface,
                t.raised,
                t.cursorline,
                t.diff.add_bg,
                t.diff.del_bg,
            ] {
                assert_eq!(left(t.text, plane), Modifier::empty(), "{id:?}");
            }
        }
    }
}
