//! Translate GPUI's window-relative logical pixels using the very same snapped
//! device cells as the painter. Selection, panes and `nomouse` belong to WSL.
use crate::{EditorWindow, grid::Geometry};
use gpui::{
    App, Bounds, DispatchPhase, Entity, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, ScrollDelta, ScrollEvent, Window,
};
use strop_bridge::{
    Client,
    input::{Input, Modifiers, MouseButton, MouseEvent, MouseKind, Wheel},
};

#[derive(Clone, Copy)]
struct Surface {
    bounds: Bounds<Pixels>,
    g: Geometry,
    size: (u16, u16),
}
impl Surface {
    fn cell(self, p: Point<Pixels>) -> (u16, u16) {
        let p = p - self.bounds.origin;
        let axis = |pos: Pixels, step: u32, cells: u16| {
            ((f32::from(pos) * self.g.scale / step as f32).floor() as u16).min(cells - 1)
        };
        (
            axis(p.x, self.g.width, self.size.0),
            axis(p.y, self.g.height, self.size.1),
        )
    }
}
fn button(b: gpui::MouseButton) -> Option<MouseButton> {
    Some(match b {
        gpui::MouseButton::Left => MouseButton::Left,
        gpui::MouseButton::Right => MouseButton::Right,
        gpui::MouseButton::Middle => MouseButton::Middle,
        _ => return None,
    })
}
fn report(kind: MouseKind, (column, row): (u16, u16), m: gpui::Modifiers, clicks: usize) -> Client {
    Client::Input(Input::Mouse(MouseEvent {
        kind,
        column,
        row,
        clicks: (clicks.saturating_sub(1) % 3 + 1) as u8,
        modifiers: Modifiers {
            control: m.control,
            shift: m.shift,
            alt: m.alt,
            super_key: m.platform,
            ..Default::default()
        },
    }))
}
#[derive(Default)]
pub struct Pointer {
    last: Option<(MouseButton, (u16, u16))>,
    fraction: [f64; 2],
}
impl Pointer {
    fn button(
        &mut self,
        s: Surface,
        kind: MouseKind,
        p: Point<Pixels>,
        m: gpui::Modifiers,
        clicks: usize,
    ) -> Option<Client> {
        let cell = s.cell(p);
        match kind {
            MouseKind::Press(b) => self.last = Some((b, cell)),
            MouseKind::Drag(b) => {
                let (held, last) = self.last.as_mut()?;
                if *held != b || *last == cell {
                    return None;
                }
                *last = cell;
            }
            MouseKind::Release(_) => self.last = None,
            MouseKind::Wheel(_) => unreachable!(),
        }
        Some(report(kind, cell, m, clicks))
    }
    fn scroll(&mut self, delta: [f64; 2], mut send: impl FnMut(Wheel)) {
        for ((fraction, delta), (positive, negative)) in self
            .fraction
            .iter_mut()
            .zip(delta)
            .zip([(Wheel::Left, Wheel::Right), (Wheel::Up, Wheel::Down)])
        {
            *fraction += delta;
            let whole = fraction.trunc();
            *fraction -= whole;
            for _ in 0..whole.abs() as usize {
                send(if whole > 0. { positive } else { negative });
            }
        }
    }
}
// The native backend already SetCapture's the HWND on press. Div hover
// handlers would discard the captured moves/releases outside its bounds.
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
    let s = Surface { bounds, g, size };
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
        if let Some(b) = button(e.button)
            && let Some(msg) = v.pointer.button(
                s,
                MouseKind::Press(b),
                e.position,
                e.modifiers,
                e.click_count,
            )
        {
            v.send(msg, cx)
        }
    });
    on(w, &view, move |e: &MouseUpEvent, v, cx| {
        if let Some(b) = button(e.button)
            && let Some(msg) =
                v.pointer
                    .button(s, MouseKind::Release(b), e.position, e.modifiers, 1)
        {
            v.send(msg, cx)
        }
    });
    on(w, &view, move |e: &MouseMoveEvent, v, cx| {
        if let Some(b) = e.pressed_button.and_then(button)
            && let Some(msg) = v
                .pointer
                .button(s, MouseKind::Drag(b), e.position, e.modifiers, 1)
        {
            v.send(msg, cx)
        }
    });
    on(w, &view, move |e: &ScrollEvent, v, cx| {
        let delta = match e.delta {
            ScrollDelta::Lines(p) => match crate::platform::wheel_notches(p) {
                Ok(n) => n,
                Err(err) => {
                    v.notice = Some(format!("wheel settings: {err}"));
                    cx.notify();
                    return;
                }
            },
            // DirectManipulation reports logical pixels. A server wheel step
            // scrolls three lines or six columns; retain the sub-step remainder.
            ScrollDelta::Pixels(p) => [
                f64::from(f32::from(p.x) * g.scale) / (6. * f64::from(g.width)),
                f64::from(f32::from(p.y) * g.scale) / (3. * f64::from(g.height)),
            ],
        };
        let cell = s.cell(e.position);
        let mut steps = Vec::new();
        v.pointer.scroll(delta, |d| {
            steps.push(report(MouseKind::Wheel(d), cell, e.modifiers, 1))
        });
        for msg in steps {
            v.send(msg, cx);
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};
    #[test]
    fn clamped_drag_sends_only_cell_crossings_in_paint_coordinates() {
        for scale in [1.25, 1.5] {
            let g = Geometry::new(9., 19., scale);
            let origin = point(px(12.), px(3.));
            let s = Surface {
                bounds: Bounds::new(origin, size(px(55.), px(45.))),
                size: (5, 2),
                g,
            };
            let mut pointer = Pointer::default();
            let left = MouseButton::Left;
            let run = |kind, x, y| (kind, origin + point(px(x / scale), px(y / scale)));
            let reports: Vec<_> = [
                run(MouseKind::Press(left), g.width as f32 + 1., 0.),
                run(MouseKind::Drag(left), g.width as f32 + 2., 1.),
                run(MouseKind::Drag(left), 999., 999.),
                run(MouseKind::Release(left), -5., 999.),
            ]
            .into_iter()
            .filter_map(|(kind, pos)| pointer.button(s, kind, pos, Default::default(), 1))
            .collect();
            let expected = [
                (MouseKind::Press(left), (1, 0)),
                (MouseKind::Drag(left), (4, 1)),
                (MouseKind::Release(left), (0, 1)),
            ]
            .map(|(kind, cell)| report(kind, cell, Default::default(), 1));
            assert_eq!(reports, expected);
        }
    }
    #[test]
    fn cycles_platform_count_and_accumulates_signed_wheel_fractions() {
        for (count, want) in [1, 2, 3, 1, 2].into_iter().enumerate() {
            assert!(
                matches!(report(MouseKind::Press(MouseButton::Left),(0,0),Default::default(),count+1),Client::Input(Input::Mouse(m)) if m.clicks==want)
            );
        }
        let mut p = Pointer::default();
        let mut got = Vec::new();
        for d in [[0.5, -0.75], [-0.25, 0.25], [0.75, -1.5], [-2., 1.]] {
            p.scroll(d, |w| got.push(w));
        }
        assert_eq!(
            got,
            [
                Wheel::Left,
                Wheel::Down,
                Wheel::Down,
                Wheel::Right,
                Wheel::Right,
                Wheel::Up
            ]
        );
    }
}
