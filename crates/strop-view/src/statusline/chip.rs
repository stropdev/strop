//! The fixed-width mode chip (0088 §2, 0098 §3.2): ten cells for every
//! mode name — the longest label and a cell either side — so the path
//! beside it never jumps and no label touches the chip's edge. The colour is the mode token; the
//! label says which surface owns the keys.

use ratatui::style::{Modifier, Style};
use strop_engine::view::{Chip, ChipTone};

use crate::style::Tokens;

/// Every chip is exactly this many cells wide.
pub(super) use strop_engine::view::keyrow::CHIP_CELLS as WIDTH;
/// The longest label the chip holds whole.
const LABEL: usize = WIDTH - 2;

/// The chip text (padded to [`WIDTH`]) and its colour.
pub(crate) fn chip(chip: &Chip, t: &Tokens) -> (String, Style) {
    let filled = |color| Style::default().fg(t.on_accent).bg(color);
    let style = match chip.tone {
        ChipTone::Normal => Style::default().fg(t.secondary),
        ChipTone::Insert => filled(t.mode_insert),
        ChipTone::Pending => filled(t.mode_pending),
        ChipTone::Visual => filled(t.mode_visual),
        ChipTone::Excerpt => filled(t.mode_excerpt),
    };
    (pad(chip.label), style.add_modifier(Modifier::BOLD))
}

/// Centre a label in the chip's cells, the odd cell on the right; a
/// label too long for the chip is cut, never allowed to widen it or to
/// take its padding.
fn pad(label: &str) -> String {
    let label: String = label.chars().take(LABEL).collect();
    let free = WIDTH.saturating_sub(label.chars().count());
    let left = free.checked_div(2).unwrap_or(0);
    format!(
        "{}{label}{}",
        " ".repeat(left),
        " ".repeat(free.saturating_sub(left))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_pads_to_the_chip_width() {
        for label in [
            "NORMAL", "INSERT", "VISUAL", "V-LINE", "V-BLOCK", "PENDING", "TERMINAL", "FILES",
            "SEARCH", "SYMBOLS", "BUFFERS", "COMMAND", "PIPE", "DIAG", "JUMPS", "THEME", "LOCS",
            "REMOTE", "TAB SIZE", "ACTIONS", "BRANCHES", "REVIEW", "UNDO", "FOLDER", "CONFIRM",
            "SHELL", "FILTER", "EXCERPT", "",
        ] {
            let chip = pad(label);
            assert_eq!(chip.chars().count(), WIDTH, "{label:?}");
            assert!(chip.contains(label));
            assert!(chip.starts_with(' ') && chip.ends_with(' '), "{chip:?}");
        }
        assert_eq!(pad("NORMAL"), "  NORMAL  ");
        assert_eq!(pad("V-BLOCK"), " V-BLOCK  ");
        assert_eq!(pad("TERMINAL"), " TERMINAL ");
        assert_eq!(pad("TOO-LONG-LABEL"), " TOO-LONG ");
    }
}
