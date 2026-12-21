//! The window's pointer rules without a window: pixel to cell, the button and modifier
//! mapping, click counting, drag deduplication and wheel accumulation. Nothing here knows
//! GPUI, so it is tested on any host. The engine owns selection, scrolling and panes;
//! this only says what the pointer did, and nothing at all while `mouse_capture` is off.
use strop_bridge::input::{Modifiers, MouseButton, MouseEvent, MouseKind, Wheel};

/// The painter's snapped device cells (`grid::Geometry`) over the grid the editor last sent.
#[derive(Clone, Copy)]
pub struct Cells {
    pub scale: f32,
    pub width: u32,
    pub height: u32,
    pub size: (u16, u16),
}
impl Cells {
    /// The cell under a point given in logical pixels from the grid's top-left corner.
    /// Points outside the grid clamp to its nearest edge cell.
    pub fn at(self, x: f32, y: f32) -> (u16, u16) {
        let axis = |pos: f32, step: u32, cells: u16| {
            ((pos * self.scale / step as f32).floor() as u16).min(cells.saturating_sub(1))
        };
        (
            axis(x, self.width, self.size.0),
            axis(y, self.height, self.size.1),
        )
    }
    /// A pixel scroll as server wheel steps; a step scrolls three lines or six columns.
    pub fn wheel_steps(self, dx: f32, dy: f32) -> [f64; 2] {
        [
            f64::from(dx * self.scale) / (6. * f64::from(self.width)),
            f64::from(dy * self.scale) / (3. * f64::from(self.height)),
        ]
    }
}
pub fn modifiers(control: bool, shift: bool, alt: bool, platform: bool) -> Modifiers {
    Modifiers {
        control,
        shift,
        alt,
        super_key: platform,
        ..Default::default()
    }
}
fn report(
    kind: MouseKind,
    (column, row): (u16, u16),
    modifiers: Modifiers,
    clicks: u8,
) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        clicks,
        modifiers,
    }
}
/// What the pointer has done since the last report. `on` is the `mouse_capture` fact: while
/// it is off nothing is reported and no gesture state survives.
#[derive(Default)]
pub struct Pointer {
    held: Option<(MouseButton, (u16, u16))>,
    /// The last press, to count presses of one button on one cell.
    pressed: Option<(MouseButton, (u16, u16), u8)>,
    fraction: [f64; 2],
    /// The notice strip: clicks on it are not the editor's.
    pub strip: super::strip::Strip,
}
impl Pointer {
    /// `platform_clicks` is the OS's running count (it grows while presses are quick and
    /// close, in pixels); the report counts 1, 2, 3 and starts over, and starts over at
    /// once on another cell or button, as the bridge defines it.
    pub fn press(
        &mut self,
        on: bool,
        button: MouseButton,
        cell: (u16, u16),
        modifiers: Modifiers,
        platform_clicks: usize,
    ) -> Option<MouseEvent> {
        if !self.live(on) {
            return None;
        }
        let clicks = match self.pressed {
            Some((b, c, n)) if b == button && c == cell && platform_clicks > 1 => n % 3 + 1,
            _ => 1,
        };
        self.pressed = Some((button, cell, clicks));
        self.held = Some((button, cell));
        Some(report(MouseKind::Press(button), cell, modifiers, clicks))
    }
    /// Only a move into another cell, with the pressed button still held, is a drag.
    pub fn drag(
        &mut self,
        on: bool,
        button: MouseButton,
        cell: (u16, u16),
        modifiers: Modifiers,
    ) -> Option<MouseEvent> {
        if !self.live(on) {
            return None;
        }
        let (held, last) = self.held.as_mut()?;
        if *held != button || *last == cell {
            return None;
        }
        *last = cell;
        Some(report(MouseKind::Drag(button), cell, modifiers, 1))
    }
    pub fn release(
        &mut self,
        on: bool,
        button: MouseButton,
        cell: (u16, u16),
        modifiers: Modifiers,
    ) -> Option<MouseEvent> {
        if !self.live(on) {
            return None;
        }
        self.held = None;
        Some(report(MouseKind::Release(button), cell, modifiers, 1))
    }
    /// The window lost focus mid-gesture and will not see the release: end it where it was.
    pub fn cancel(&mut self, on: bool) -> Option<MouseEvent> {
        let (button, cell) = self.held.take()?;
        on.then(|| report(MouseKind::Release(button), cell, Modifiers::default(), 1))
    }
    /// Whole wheel steps for `delta` (steps; left and up are positive), keeping the part of
    /// a step not yet reached for the next call, per axis and sign.
    pub fn scroll(
        &mut self,
        on: bool,
        delta: [f64; 2],
        cell: (u16, u16),
        modifiers: Modifiers,
    ) -> Vec<MouseEvent> {
        if !self.live(on) {
            return Vec::new();
        }
        let mut steps = Vec::new();
        for ((fraction, delta), (positive, negative)) in self
            .fraction
            .iter_mut()
            .zip(delta)
            .zip([(Wheel::Left, Wheel::Right), (Wheel::Up, Wheel::Down)])
        {
            *fraction += delta;
            let whole = fraction.trunc();
            *fraction -= whole;
            let wheel = if whole > 0. { positive } else { negative };
            for _ in 0..whole.abs() as usize {
                steps.push(report(MouseKind::Wheel(wheel), cell, modifiers, 1));
            }
        }
        steps
    }
    fn live(&mut self, on: bool) -> bool {
        if !on {
            *self = Self::default();
        }
        on
    }
}
#[cfg(test)]
mod tests;
