//! Keeping clicks on the notice strip away from the editor. The strip is drawn over the
//! bottom rows and has its own Copy and Dismiss handlers, but GPUI runs every window-level
//! mouse listener whatever element is under the pointer, so the window decides itself.
//! A press on the strip is swallowed together with the drag and the release that follow
//! it; a drag that began in the editor still ends there even if it ends over the strip,
//! or the editor would be left holding a selection.
use std::{cell::Cell, rc::Rc};

/// The strip's area in window coordinates (GPUI's logical pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}
impl Rect {
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}
/// Where the strip is, as painted last, and whether the press now held began on it.
#[derive(Default)]
pub struct Strip {
    area: Rc<Cell<Option<Rect>>>,
    pressed: bool,
}
impl Strip {
    /// The cell the strip's painter fills in (and clears when there is no strip).
    pub fn area(&self) -> Rc<Cell<Option<Rect>>> {
        self.area.clone()
    }
    fn over(&self, x: f32, y: f32) -> bool {
        self.area.get().is_some_and(|r| r.contains(x, y))
    }
    /// A press at `(x, y)`: `true` when the editor should get it.
    pub fn press(&mut self, x: f32, y: f32) -> bool {
        self.pressed = self.over(x, y);
        !self.pressed
    }
    /// A release: `true` when the editor should get it. The release of a press that began
    /// on the strip stays with the strip wherever it lands.
    pub fn release(&mut self) -> bool {
        !std::mem::take(&mut self.pressed)
    }
    /// A drag step: `true` when the editor should get it.
    pub fn drag(&self) -> bool {
        !self.pressed
    }
    /// A wheel step at `(x, y)`: `true` when the editor should get it.
    pub fn scroll(&self, x: f32, y: f32) -> bool {
        !self.over(x, y)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn strip() -> Strip {
        let s = Strip::default();
        s.area().set(Some(Rect {
            left: 0.0,
            top: 90.0,
            right: 100.0,
            bottom: 100.0,
        }));
        s
    }
    #[test]
    fn a_press_inside_the_strip_never_reaches_the_editor() {
        let mut s = strip();
        assert!(!s.press(10.0, 95.0));
        assert!(!s.drag());
        assert!(!s.release());
        assert!(s.release(), "the flag is spent by the release");
    }
    #[test]
    fn a_press_outside_goes_through_and_so_does_its_release_over_the_strip() {
        let mut s = strip();
        assert!(s.press(10.0, 50.0));
        assert!(s.drag());
        assert!(s.release());
    }
    #[test]
    fn the_edges_are_half_open() {
        let mut s = strip();
        assert!(!s.press(0.0, 90.0));
        assert!(s.press(100.0, 95.0));
        assert!(s.press(10.0, 100.0));
        assert!(s.press(10.0, 89.9));
    }
    #[test]
    fn without_a_strip_everything_goes_through() {
        let mut s = Strip::default();
        assert!(s.press(10.0, 95.0));
        assert!(s.scroll(10.0, 95.0));
        s.area().set(None);
        assert!(s.press(10.0, 95.0));
    }
    #[test]
    fn the_wheel_over_the_strip_is_kept_from_the_editor() {
        let s = strip();
        assert!(!s.scroll(10.0, 95.0));
        assert!(s.scroll(10.0, 10.0));
    }
    #[test]
    fn a_new_press_forgets_a_press_whose_release_never_came() {
        let mut s = strip();
        assert!(!s.press(10.0, 95.0));
        assert!(s.press(10.0, 10.0));
        assert!(s.release());
    }
}
