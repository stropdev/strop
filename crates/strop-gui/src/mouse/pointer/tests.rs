use super::*;

const LEFT: MouseButton = MouseButton::Left;
const NONE: Modifiers = Modifiers {
    shift: false,
    control: false,
    alt: false,
    super_key: false,
    hyper: false,
    meta: false,
};
fn cells(scale: f32) -> Cells {
    Cells {
        scale,
        width: (9. * scale).round() as u32,
        height: (19. * scale).round() as u32,
        size: (5, 2),
    }
}
#[test]
fn a_point_maps_to_the_painters_device_cell_and_clamps_to_the_grid() {
    for scale in [1., 1.25, 1.5, 2.] {
        let c = cells(scale);
        let w = c.width as f32 / scale;
        let h = c.height as f32 / scale;
        assert_eq!(c.at(0., 0.), (0, 0));
        assert_eq!(c.at(w * 1.01, h * 0.99), (1, 0));
        assert_eq!(c.at(w * 4.99, h * 1.01), (4, 1));
        // Past the grid, and before it (the OS captures the pointer during a drag).
        assert_eq!(c.at(999., 999.), (4, 1));
        assert_eq!(c.at(-5., -5.), (0, 0));
    }
}
#[test]
fn a_drag_reports_only_cell_crossings_with_the_button_that_is_held() {
    let mut p = Pointer::default();
    assert_eq!(p.drag(true, LEFT, (1, 0), NONE), None, "no press yet");
    p.press(true, LEFT, (1, 0), NONE, 1);
    assert_eq!(p.drag(true, LEFT, (1, 0), NONE), None, "same cell");
    assert_eq!(p.drag(true, MouseButton::Right, (2, 0), NONE), None);
    let moved = p.drag(true, LEFT, (4, 1), NONE).unwrap();
    assert_eq!(
        (moved.kind, moved.column, moved.row),
        (MouseKind::Drag(LEFT), 4, 1)
    );
    assert_eq!(p.drag(true, LEFT, (4, 1), NONE), None);
    let up = p.release(true, LEFT, (0, 1), NONE).unwrap();
    assert_eq!(
        (up.kind, up.column, up.row),
        (MouseKind::Release(LEFT), 0, 1)
    );
    assert_eq!(p.drag(true, LEFT, (3, 1), NONE), None, "released");
}
#[test]
fn clicks_count_one_two_three_and_restart_on_another_cell_or_button() {
    let mut p = Pointer::default();
    let count =
        |p: &mut Pointer, b, cell, platform| p.press(true, b, cell, NONE, platform).unwrap().clicks;
    let same: Vec<u8> = (1..=5).map(|n| count(&mut p, LEFT, (2, 1), n)).collect();
    assert_eq!(same, [1, 2, 3, 1, 2]);
    assert_eq!(count(&mut p, LEFT, (3, 1), 3), 1, "another cell");
    assert_eq!(count(&mut p, LEFT, (3, 1), 2), 2);
    assert_eq!(
        count(&mut p, MouseButton::Right, (3, 1), 2),
        1,
        "another button"
    );
    assert_eq!(
        count(&mut p, LEFT, (3, 1), 1),
        1,
        "the OS restarted its count"
    );
}
#[test]
fn a_platform_count_of_one_restarts_even_on_the_same_cell_and_button() {
    let mut p = Pointer::default();
    let count =
        |p: &mut Pointer, platform| p.press(true, LEFT, (2, 1), NONE, platform).unwrap().clicks;
    assert_eq!(
        [count(&mut p, 1), count(&mut p, 2), count(&mut p, 1)],
        [1, 2, 1]
    );
}
#[test]
fn each_modifier_maps_to_its_own_field() {
    let only = |m: Modifiers| [m.control, m.shift, m.alt, m.super_key, m.hyper, m.meta];
    assert_eq!(
        only(modifiers(true, false, false, false)),
        [true, false, false, false, false, false]
    );
    assert_eq!(
        only(modifiers(false, true, false, false)),
        [false, true, false, false, false, false]
    );
    assert_eq!(
        only(modifiers(false, false, true, false)),
        [false, false, true, false, false, false]
    );
    assert_eq!(
        only(modifiers(false, false, false, true)),
        [false, false, false, true, false, false]
    );
}
#[test]
fn modifiers_map_the_windows_key_to_super() {
    let m = modifiers(true, false, true, true);
    assert_eq!(
        m,
        Modifiers {
            control: true,
            alt: true,
            super_key: true,
            ..NONE
        }
    );
}
#[test]
fn wheel_fractions_accumulate_per_axis_and_sign() {
    let mut p = Pointer::default();
    let mut got = Vec::new();
    for d in [[0.5, -0.75], [-0.25, 0.25], [0.75, -1.5], [-2., 1.]] {
        got.extend(p.scroll(true, d, (0, 0), NONE).into_iter().map(|e| e.kind));
    }
    let wheel = MouseKind::Wheel;
    assert_eq!(
        got,
        [
            wheel(Wheel::Left),
            wheel(Wheel::Down),
            wheel(Wheel::Down),
            wheel(Wheel::Right),
            wheel(Wheel::Right),
            wheel(Wheel::Up),
        ]
    );
}
#[test]
fn a_pixel_scroll_is_a_server_step_per_three_lines_or_six_columns() {
    let c = cells(1.5);
    let (w, h) = (c.width as f32 / 1.5, c.height as f32 / 1.5);
    let near = |got: [f64; 2], want: [f64; 2]| {
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-5),
            "{got:?}"
        );
    };
    near(c.wheel_steps(6. * w, 3. * h), [1., 1.]);
    near(c.wheel_steps(-3. * w, -1.5 * h), [-0.5, -0.5]);
}
#[test]
fn nothing_is_reported_while_capture_is_off_and_no_gesture_survives_it() {
    let mut p = Pointer::default();
    p.press(true, LEFT, (1, 1), NONE, 1);
    p.scroll(true, [0., 0.5], (0, 0), NONE);
    assert_eq!(p.press(false, LEFT, (1, 1), NONE, 1), None);
    assert_eq!(p.release(false, LEFT, (1, 1), NONE), None);
    assert!(p.scroll(false, [0., 9.], (0, 0), NONE).is_empty());
    // Capture is back: the half step and the old drag are gone.
    assert_eq!(p.drag(true, LEFT, (2, 1), NONE), None);
    assert!(p.scroll(true, [0., 0.5], (0, 0), NONE).is_empty());
}
#[test]
fn losing_focus_ends_a_drag_where_it_was_and_only_once() {
    let mut p = Pointer::default();
    assert_eq!(p.cancel(true), None, "nothing held");
    p.press(true, LEFT, (1, 1), NONE, 1);
    p.drag(true, LEFT, (3, 0), NONE);
    let up = p.cancel(true).unwrap();
    assert_eq!(
        (up.kind, up.column, up.row),
        (MouseKind::Release(LEFT), 3, 0)
    );
    assert_eq!(p.cancel(true), None);
}
