//! The window's mouse: GPUI's window-relative logical pixels, mapped with the painter's own
//! snapped device cells, become `Input::Mouse` reports (rules in `pointer`). The editor owns
//! selection, scrolling, panes and the `mouse` option; the window sends nothing while the
//! `mouse_capture` fact is false (`:set mouse=`).
mod pointer;
pub mod strip;
use crate::{EditorWindow, grid::Geometry};
use gpui::{
    App, Bounds, DispatchPhase, Entity, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, ScrollDelta, ScrollEvent, Window,
};
pub use pointer::Pointer;
use pointer::{Cells, modifiers};
use strop_bridge::{
    Client,
    input::{Input, MouseButton, MouseEvent},
};

fn button(b: gpui::MouseButton) -> Option<MouseButton> {
    Some(match b {
        gpui::MouseButton::Left => MouseButton::Left,
        gpui::MouseButton::Right => MouseButton::Right,
        gpui::MouseButton::Middle => MouseButton::Middle,
        gpui::MouseButton::Navigate(_) => return None,
    })
}
fn mods(m: gpui::Modifiers) -> strop_bridge::input::Modifiers {
    modifiers(m.control, m.shift, m.alt, m.platform)
}
/// Where the strip was painted, for `Strip`.
pub fn strip_rect(b: Bounds<Pixels>) -> strip::Rect {
    strip::Rect {
        left: f32::from(b.origin.x),
        top: f32::from(b.origin.y),
        right: f32::from(b.origin.x + b.size.width),
        bottom: f32::from(b.origin.y + b.size.height),
    }
}
fn wire(e: MouseEvent) -> Client {
    Client::Input(Input::Mouse(e))
}
impl EditorWindow {
    /// The `mouse_capture` fact, as the editor last sent it. Absent means off.
    fn mouse_on(&self) -> bool {
        self.grid.borrow().facts.mouse_capture == Some(true)
    }
    /// The window lost focus: no release will arrive, so end a drag in progress.
    pub fn cancel_pointer(&mut self, cx: &mut gpui::Context<Self>) {
        let on = self.mouse_on();
        if let Some(release) = self.pointer.cancel(on) {
            self.send(wire(release), cx);
        }
    }
}
// The native backend already SetCapture's the window on a press, so the moves and the
// release of a drag arrive even outside the bounds; element hover handlers would drop them.
pub fn listen(
    view: Entity<EditorWindow>,
    g: Geometry,
    bounds: Bounds<Pixels>,
    size: (u16, u16),
    w: &mut Window,
) {
    if size.0 == 0 || size.1 == 0 {
        return;
    }
    let cells = Cells {
        scale: g.scale,
        width: g.width,
        height: g.height,
        size,
    };
    let at = move |p: Point<Pixels>| {
        let p = p - bounds.origin;
        cells.at(f32::from(p.x), f32::from(p.y))
    };
    fn on<E: gpui::MouseEvent>(
        w: &mut Window,
        view: &Entity<EditorWindow>,
        mut f: impl FnMut(&E, &mut EditorWindow, &mut gpui::Context<EditorWindow>) + 'static,
    ) {
        let view = view.clone();
        w.on_mouse_event(move |e: &E, phase, _, cx: &mut App| {
            if phase == DispatchPhase::Bubble {
                view.update(cx, |v, cx| {
                    if !v.closing && v.fatal.is_none() {
                        f(e, v, cx)
                    }
                });
            }
        });
    }
    on(w, &view, move |e: &MouseDownEvent, v, cx| {
        let on = v.mouse_on();
        if !v
            .pointer
            .strip
            .press(f32::from(e.position.x), f32::from(e.position.y))
        {
            return;
        }
        if let Some(b) = button(e.button)
            && let Some(msg) =
                v.pointer
                    .press(on, b, at(e.position), mods(e.modifiers), e.click_count)
        {
            v.send(wire(msg), cx)
        }
    });
    on(w, &view, move |e: &MouseUpEvent, v, cx| {
        let on = v.mouse_on();
        if !v.pointer.strip.release() {
            return;
        }
        if let Some(b) = button(e.button)
            && let Some(msg) = v.pointer.release(on, b, at(e.position), mods(e.modifiers))
        {
            v.send(wire(msg), cx)
        }
    });
    on(w, &view, move |e: &MouseMoveEvent, v, cx| {
        let on = v.mouse_on();
        if !v.pointer.strip.drag() {
            return;
        }
        if let Some(b) = e.pressed_button.and_then(button)
            && let Some(msg) = v.pointer.drag(on, b, at(e.position), mods(e.modifiers))
        {
            v.send(wire(msg), cx)
        }
    });
    on(w, &view, move |e: &ScrollEvent, v, cx| {
        let on = v.mouse_on();
        if !v
            .pointer
            .strip
            .scroll(f32::from(e.position.x), f32::from(e.position.y))
        {
            return;
        }
        let steps = match e.delta {
            ScrollDelta::Lines(p) => match crate::platform::wheel_notches(p) {
                Ok(n) => n,
                Err(err) => {
                    v.notice = Some(format!("wheel settings: {err}"));
                    cx.notify();
                    return;
                }
            },
            // DirectManipulation reports logical pixels.
            ScrollDelta::Pixels(p) => cells.wheel_steps(f32::from(p.x), f32::from(p.y)),
        };
        for msg in v
            .pointer
            .scroll(on, steps, at(e.position), mods(e.modifiers))
        {
            v.send(wire(msg), cx);
        }
    });
}
