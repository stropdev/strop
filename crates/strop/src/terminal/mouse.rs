//! Mouse reports (mouse RFC §1): strop asks for button and drag reports in
//! SGR form (modes 1002 and 1006, never the motion flood of 1003), decodes
//! `CSI < b ; x ; y M/m` into a typed event, and counts clicks here, where
//! the bytes are read, so the engine never reads a clock and a recorded
//! session replays exactly.
use std::time::{Duration, Instant};
use strop_core::frontend_input::{Modifiers, MouseButton, MouseEvent, MouseKind, Wheel};

/// Button and drag reports, SGR coordinates.
pub(super) const CAPTURE: &str = "\x1b[?1002h\x1b[?1006h";
/// Withdrawn in the reverse order.
pub(super) const RELEASE: &str = "\x1b[?1006l\x1b[?1002l";

/// Presses this close together on one cell count as one double or triple
/// click (Vim's `mousetime`).
const CLICK_GAP: Duration = Duration::from_millis(500);

/// `CSI < b ; x ; y M` (press, drag, wheel) or `… m` (release): the
/// parameters after `CSI` and the final byte.
pub(super) fn sgr(params: &str, last: u8) -> Option<MouseEvent> {
    let mut fields = params.strip_prefix('<')?.split(';');
    let code: u16 = fields.next()?.parse().ok()?;
    let column: u16 = fields.next()?.parse().ok()?;
    let row: u16 = fields.next()?.parse().ok()?;
    if fields.next().is_some() {
        return None;
    }
    let modifiers = Modifiers {
        shift: code & 4 != 0,
        alt: code & 8 != 0,
        control: code & 16 != 0,
        ..Modifiers::default()
    };
    let button = match code & 3 {
        0 => Some(MouseButton::Left),
        1 => Some(MouseButton::Middle),
        2 => Some(MouseButton::Right),
        _ => None,
    };
    let kind = if code & 64 != 0 {
        MouseKind::Wheel(match code & 3 {
            0 => Wheel::Up,
            1 => Wheel::Down,
            2 => Wheel::Left,
            _ => Wheel::Right,
        })
    } else if code & 32 != 0 {
        // motion without a button is mode 1003's, which is never asked for
        MouseKind::Drag(button?)
    } else if last == b'm' {
        MouseKind::Release(button?)
    } else {
        MouseKind::Press(button?)
    };
    Some(MouseEvent {
        kind,
        // SGR coordinates are one-based
        column: column.saturating_sub(1),
        row: row.saturating_sub(1),
        modifiers,
        clicks: 1,
    })
}

/// The last press: a press of the same button on the same cell within
/// [`CLICK_GAP`] counts up to a triple click, then starts again.
#[derive(Default)]
pub(super) struct Clicks {
    last: Option<(MouseButton, u16, u16, Instant)>,
    count: u8,
}

impl Clicks {
    pub(super) fn count(&mut self, event: &mut MouseEvent, now: Instant) {
        let MouseKind::Press(button) = event.kind else {
            return;
        };
        let again = self.last.is_some_and(|(last, column, row, at)| {
            last == button
                && column == event.column
                && row == event.row
                && now.saturating_duration_since(at) <= CLICK_GAP
        });
        self.count = if again { self.count % 3 + 1 } else { 1 };
        self.last = Some((button, event.column, event.row, now));
        event.clicks = self.count;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: MouseKind, column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers: Modifiers::default(),
            clicks: 1,
        }
    }

    #[test]
    fn sgr_reports_are_presses_drags_releases_and_wheels() {
        let left = MouseButton::Left;
        assert_eq!(sgr("<0;5;3", b'M'), Some(at(MouseKind::Press(left), 4, 2)));
        assert_eq!(
            sgr("<0;5;3", b'm'),
            Some(at(MouseKind::Release(left), 4, 2))
        );
        assert_eq!(sgr("<32;9;3", b'M'), Some(at(MouseKind::Drag(left), 8, 2)));
        assert_eq!(
            sgr("<2;1;1", b'M'),
            Some(at(MouseKind::Press(MouseButton::Right), 0, 0))
        );
        assert_eq!(
            sgr("<1;1;1", b'M'),
            Some(at(MouseKind::Press(MouseButton::Middle), 0, 0))
        );
        for (code, wheel) in [
            (64, Wheel::Up),
            (65, Wheel::Down),
            (66, Wheel::Left),
            (67, Wheel::Right),
        ] {
            assert_eq!(
                sgr(&format!("<{code};10;20"), b'M'),
                Some(at(MouseKind::Wheel(wheel), 9, 19))
            );
        }
    }

    #[test]
    fn sgr_modifiers_and_refusals() {
        let event = sgr("<28;1;1", b'M').unwrap();
        assert_eq!(
            event.modifiers,
            Modifiers {
                shift: true,
                alt: true,
                control: true,
                ..Modifiers::default()
            }
        );
        // motion with no button (mode 1003) and malformed reports
        assert_eq!(sgr("<35;1;1", b'M'), None);
        assert_eq!(sgr("<0;1", b'M'), None);
        assert_eq!(sgr("<0;1;1;1", b'M'), None);
        assert_eq!(sgr("0;1;1", b'M'), None);
    }

    #[test]
    fn quick_presses_on_one_cell_count_to_three_then_start_again() {
        let mut clicks = Clicks::default();
        let start = Instant::now();
        let press = |clicks: &mut Clicks, column, after| {
            let mut event = at(MouseKind::Press(MouseButton::Left), column, 0);
            clicks.count(&mut event, start + Duration::from_millis(after));
            event.clicks
        };
        assert_eq!(press(&mut clicks, 3, 0), 1);
        assert_eq!(press(&mut clicks, 3, 100), 2);
        assert_eq!(press(&mut clicks, 3, 200), 3);
        assert_eq!(press(&mut clicks, 3, 300), 1);
        // too slow, or another cell, starts over
        assert_eq!(press(&mut clicks, 3, 1000), 1);
        assert_eq!(press(&mut clicks, 4, 1100), 1);
        // a release between presses does not break the count
        let mut release = at(MouseKind::Release(MouseButton::Left), 4, 0);
        clicks.count(&mut release, start + Duration::from_millis(1150));
        assert_eq!(press(&mut clicks, 4, 1200), 2);
    }
}
