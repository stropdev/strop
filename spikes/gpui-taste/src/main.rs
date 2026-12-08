use gpui::{prelude::*, *};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
#[cfg(windows)]
mod dpi;
mod input;
mod paint;
#[cfg(windows)]
mod scripted;
use input::Text;
use paint::{FRAMES, Frame};

#[derive(Default)]
struct Stamp {
    serial: Cell<u64>,
    elapsed: Cell<Duration>,
}
struct Taste {
    frames: Rc<Vec<Frame>>,
    scene: usize,
    focus: FocusHandle,
    text: Text,
    stamp: Rc<Stamp>,
}

// Force a fresh view + scene and present it. The serial check catches an accidentally
// retained canvas. Log outside the measured region; no logging per glyph or per row.
fn samples(w: &mut Window, stamp: Rc<Stamp>, n: usize) {
    let mut collector = FrameTimingCollector::new();
    let before = stamp.serial.get();
    w.refresh();
    w.on_next_frame(move |w, _| {
        let mut draw = None;
        let mut elapsed = None;
        for event in collector.collect_unseen() {
            match event {
                FrameEvent::Draw(t) => draw = Some(t.draw_start),
                FrameEvent::Present(t) => {
                    if let Some(start) = draw.take() {
                        elapsed = Some(t.present_end.duration_since(start));
                    }
                }
            }
        }
        let Some(elapsed) = elapsed else {
            samples(w, stamp, n);
            return;
        };
        assert!(stamp.serial.get() > before, "redraw bypassed grid paint");
        let scale = w.scale_factor();
        let b = w.viewport_size();
        println!(
            "sample={n} scale={scale} client={}x{} canvas_us={} draw_present_us={}",
            (f32::from(b.width) * scale).round(),
            (f32::from(b.height) * scale).round(),
            stamp.elapsed.get().as_micros(),
            elapsed.as_micros()
        );
        if n > 1 {
            samples(w, stamp, n - 1)
        }
    });
}
impl Taste {
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        println!("key-down {e:?}");
        match e.keystroke.key.as_str() {
            "f1" | "f2" | "f3" | "f4" | "f5" => {
                self.scene = (e.keystroke.key.as_bytes()[1] - b'1') as usize
            }
            "f6" => {
                self.scene = 4;
                samples(w, self.stamp.clone(), 61);
            }
            "f7" => input::pipe(),
            "f8" => {
                cx.write_to_clipboard(ClipboardItem::new_string("gpui taste".into()));
                println!(
                    "clipboard-roundtrip={}",
                    cx.read_from_clipboard().and_then(|i| i.text()).as_deref()
                        == Some("gpui taste")
                );
            }
            "f11" => w.toggle_fullscreen(),
            _ => return,
        }
        cx.notify();
    }
}
impl Render for Taste {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let frames = self.frames.clone();
        let scene = self.scene;
        let stamp = self.stamp.clone();
        let grid = canvas(
            |_, _, _| {},
            move |b, _, w, cx| {
                let focus = view.read(cx).focus.clone();
                w.handle_input(&focus, ElementInputHandler::new(b, view.clone()), cx);
                let t = Instant::now();
                paint::paint(&frames[scene], b, w, cx);
                stamp.elapsed.set(t.elapsed());
                stamp.serial.set(stamp.serial.get() + 1);
            },
        )
        .size_full();
        div()
            .id("grid")
            .role(Role::TextInput)
            .aria_label("Strop taste grid")
            .track_focus(&self.focus)
            .size_full()
            .bg(rgb(0x151820))
            .overflow_hidden()
            .on_key_down(cx.listener(Self::key))
            .on_key_up(|e, _, _| println!("key-up {e:?}"))
            .on_modifiers_changed(|e, _, _| println!("modifiers {e:?}"))
            .on_any_mouse_down(|e, _, _| println!("mouse-down {e:?}"))
            .on_mouse_up(MouseButton::Left, |e, _, _| println!("mouse-up {e:?}"))
            .on_mouse_move(|e, _, _| {
                if e.pressed_button.is_some() {
                    println!("drag {e:?}")
                }
            })
            .on_scroll(|e, _, _| println!("scroll {e:?}"))
            .child(grid)
    }
}
fn main() {
    let start = Instant::now();
    set_trace_enabled(true);
    let mut initial = FrameTimingCollector::new();
    let frames = Rc::new(FRAMES.iter().map(|s| Frame::load(s)).collect());
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1100.), px(800.)), cx);
        let bench = std::env::args().any(|a| a == "--bench");
        let scripted = std::env::args().any(|a| a == "--probe-input");
        let opening = cx.open_window(
            WindowOptions {
                focus: !bench && !scripted,
                window_bounds: Some(if bench {
                    WindowBounds::Fullscreen(bounds)
                } else {
                    WindowBounds::Windowed(bounds)
                }),
                titlebar: Some(TitlebarOptions {
                    title: Some("GPUI taste - strop".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    w.focus(&focus, cx);
                    Taste {
                        frames,
                        scene: if bench { 4 } else { 0 },
                        focus,
                        text: Text::default(),
                        stamp: Rc::default(),
                    }
                })
            },
        );
        cx.spawn(async move |cx| {
            let window = opening.await.expect("open native GPUI window");
            cx.update(|cx| {
                window
                    .update(cx, |view, w, _| {
                        #[cfg(windows)]
                        if scripted {
                            w.on_next_frame(|w, _| scripted::start(w));
                            input::pipe();
                        }
                        if bench {
                            let stamp = view.stamp.clone();
                            w.on_next_frame(move |w, _| {
                                w.on_next_frame(move |w, _| {
                                    for event in initial.collect_unseen() {
                                        if let FrameEvent::Present(t) = event {
                                            println!(
                                                "first_present_us={}",
                                                t.present_end.duration_since(start).as_micros()
                                            );
                                            break;
                                        }
                                    }
                                    #[cfg(windows)]
                                    if let Some(dpi) = std::env::args().find_map(|a| {
                                        a.strip_prefix("--dpi-message=")
                                            .map(|s| s.parse::<u16>().unwrap())
                                    }) {
                                        dpi::change(w, dpi);
                                        return;
                                    }
                                    samples(w, stamp, 61)
                                })
                            });
                        }
                    })
                    .unwrap()
            });
        })
        .detach();
        if !bench && !scripted {
            cx.activate(true);
        }
    });
}
