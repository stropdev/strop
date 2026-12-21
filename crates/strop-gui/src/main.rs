#![windows_subsystem = "windows"]
mod clipboard;
mod crash;
mod detach;
mod dropped;
mod fallback;
mod grid;
mod ime;
mod keys;
mod metrics;
mod mouse;
mod operand;
mod paint;
mod palette;
mod platform;
mod preedit;
mod session;
mod settings;
mod shutdown;
mod startup;
mod text;
mod timings;
use clipboard::rules::{Lane, Request, lane};
use gpui::{prelude::*, *};
use grid::{Geometry, Grid};
use ime::Ime;
use keys::Keys;
use session::Update;
use settings::Settings;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc,
    time::{Duration, Instant},
};
use strop_bridge::Client;
struct EditorWindow {
    settings: Rc<Settings>,
    icons: Rc<RefCell<platform::Icons>>,
    grid: Rc<RefCell<Grid>>,
    keys: Keys,
    ime: Ime,
    pointer: mouse::Pointer,
    focus: FocusHandle,
    tx: Option<mpsc::Sender<Client>>,
    clipboard: clipboard::Clipboard,
    sent_size: Option<(u16, u16)>,
    notice: Option<String>,
    /// The message the user dismissed; the strip stays hidden while it is unchanged.
    dismissed: Option<String>,
    started: Instant,
    fatal: Option<String>,
    blink: bool,
    closing: bool,
    timings: Option<Rc<timings::Timings>>,
}
impl EditorWindow {
    fn message(&self) -> Option<String> {
        self.fatal.clone().or(self.notice.clone())
    }
    fn send(&mut self, msg: Client, cx: &mut Context<Self>) {
        let Some(tx) = &self.tx else { return };
        let failed = match lane(&msg) {
            Lane::Direct => tx.send(msg).is_err(),
            Lane::Ordered => self.clipboard.send(Request::Forward(msg)).is_err(),
        };
        if failed {
            self.tx = None;
            // The writer or the pacer is gone and said nothing (a closing window expects it).
            if !self.closing {
                self.fatal
                    .get_or_insert("the connection to the editor stopped".into());
            }
            cx.notify();
        }
    }
    /// Files dropped on the window open in this session (#409): the first one, converted on
    /// a background thread because `wslpath` is a process, then sent as `Client::Open`. The
    /// editor decides what an open means (`:e`'s unsaved-work rule); nothing is typed.
    fn dropped(&mut self, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        let Some(plan) = dropped::plan(paths) else {
            return;
        };
        self.dismissed = None;
        let settings = (*self.settings).clone();
        cx.spawn(async move |view, cx| {
            let first = plan.first.clone();
            let converted = cx
                .background_executor()
                .spawn(async move { platform::dropped_path(&settings, &first) })
                .await;
            // The window may be gone by now: nothing to tell.
            shutdown::delivered(view.update(cx, |v, cx| match converted {
                Ok(path) => {
                    v.send(Client::Open { path }, cx);
                    if let Some(note) = dropped::note(&plan.first, plan.others) {
                        v.notice = Some(note);
                    }
                    cx.notify();
                }
                Err(message) => {
                    v.notice = Some(message);
                    cx.notify();
                }
            }));
        })
        .detach();
    }
    fn ask(&mut self, req: Request, cx: &mut Context<Self>) {
        if self.clipboard.send(req).is_err() {
            self.notice = Some("clipboard worker stopped".into());
            cx.notify();
        }
    }
    fn down(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.fatal.is_some() || self.closing {
            return;
        }
        if keys::reserved(&e.keystroke) {
            // Not consumed: GPUI passes it to DefWindowProc (Alt+F4, Alt+Space).
            return;
        }
        self.ime.key_down();
        if clipboard::is_paste_shortcut(e) {
            self.ask(Request::Paste, cx);
            cx.stop_propagation();
            return;
        }
        let at = Instant::now();
        if let Some(input) = self.keys.down(e) {
            self.send(Client::Input(input), cx);
            cx.stop_propagation();
        } else if let Some(t) = &self.timings {
            let grid = self.grid.borrow();
            if grid.text_input
                && let Some(focus) = grid.focus
            {
                t.down(at, focus)
            }
        }
    }
    fn up(&mut self, e: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = self.keys.up(&e.keystroke) {
            self.send(Client::Input(input), cx);
            cx.stop_propagation();
        }
    }
    /// Write the Windows clipboard on the clipboard worker; it reports a failure itself.
    fn write_clipboard(&mut self, text: String, cx: &mut Context<Self>) {
        if self.clipboard.write(text).is_err() {
            self.notice = Some("clipboard worker stopped".into());
            cx.notify();
        }
    }
    fn receive(&mut self, msg: Update, w: &mut Window, cx: &mut Context<Self>) {
        match msg {
            Update::SetClipboard(text) => self.write_clipboard(text, cx),
            Update::ClipboardRead(id) => self.ask(Request::Read(id), cx),
            Update::ChunksAgreed => self.clipboard.agree_chunks(),
            Update::CancelRead(id) => self.clipboard.cancel_read(id),
            Update::RefuseCopy(transfer, why) => {
                // Direct: a refusal does not wait behind a paste.
                if let Some(tx) = &self.tx {
                    shutdown::delivered(tx.send(Client::SetClipboardCancel { transfer }));
                }
                self.notice = Some(why);
                cx.notify();
            }
            Update::Notice(notice) => {
                self.notice = Some(notice);
                cx.notify();
            }
            Update::Frame(frame) => {
                let applied = self.grid.borrow_mut().apply(frame);
                match applied {
                    Ok(ack) => {
                        {
                            let grid = self.grid.borrow();
                            if let Some(focus) = grid.focus {
                                self.ime
                                    .frame(focus, grid.cursor.map(|c| c.0), grid.text_input);
                            }
                        }
                        self.send(ack, cx);
                        if let Some(title) = &self.grid.borrow().facts.title {
                            let dirty = if title.dirty { " ●" } else { "" };
                            w.set_window_title(&format!("{}{dirty} — strop", title.name));
                        }
                        self.blink = true;
                        cx.notify()
                    }
                    // A frame that fails its checks ends the session with the client's last
                    // message, a `Bye(Failed)` (bridge spec).
                    Err(e) => {
                        let bye = strop_bridge::Bye::new(strop_bridge::ByeKind::Failed, e.clone());
                        self.fail(e, Client::Bye(bye), cx)
                    }
                }
            }
            // Not a failure: the strip says the session is in another window. The reader has
            // ended, so there is no one to send to.
            Update::Displaced(message) => {
                self.tx = None;
                self.fatal.get_or_insert(message);
                cx.notify();
            }
            Update::Quit => {
                self.tx = None;
                if self.fatal.is_none() {
                    w.remove_window()
                }
            }
            // Any other failure just closes.
            Update::Error(e) => {
                let last = detach::failure_message(self.settings.session.is_some(), &e);
                self.fail(e, last, cx)
            }
        }
    }
    fn fail(&mut self, error: String, last: Client, cx: &mut Context<Self>) {
        self.fatal = Some(error);
        if let Some(tx) = self.tx.take() {
            shutdown::delivered(tx.send(last));
        }
        cx.notify();
    }
    fn connect(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        updates: async_channel::Receiver<Update>,
    ) {
        cx.spawn_in(w, async move |view, cx| {
            while let Ok(msg) = updates.recv().await {
                if view
                    .update_in(cx, |v, w, cx| v.receive(msg, w, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(w, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                if view
                    .update(cx, |v, cx| {
                        // The placeholder changes wording after 3 s; nothing else ticks before the first frame.
                        if v.fatal.is_none() && v.grid.borrow().size.0 == 0 {
                            cx.notify();
                        }
                        if v.grid.borrow().cursor.is_some_and(|(_, s)| s.blinking) {
                            v.blink = !v.blink;
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.observe_window_activation(w, |v, w, cx| {
            let active = w.is_window_active();
            if !active {
                for release in v.keys.deactivate() {
                    v.send(Client::Input(release), cx);
                }
            }
            if !active {
                v.cancel_pointer(cx);
            }
            v.send(Client::Focus(active), cx);
        })
        .detach();
        // A scale change (a drag to another monitor, Windows display scaling) arrives as a
        // bounds change: render again so the cell is recomputed and a new cell count is sent.
        cx.observe_window_bounds(w, |_, _, cx| cx.notify()).detach();
        self.send(Client::Focus(w.is_window_active()), cx);
        let view = cx.weak_entity();
        w.on_window_should_close(cx, move |_, cx| {
            view.update(cx, |v, cx| {
                if v.tx.is_none() || v.closing {
                    return true;
                }
                // Only `Detach` is final. `Close` may be refused (a modified buffer): the window
                // stays open and usable, and the editor's message arrives on the grid.
                let message = detach::close_message(v.settings.session.is_some());
                v.closing = message == Client::Detach;
                v.send(message, cx);
                false
            })
            .unwrap_or(true)
        });
    }
    fn surface(&self, g: Geometry, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        let grid = self.grid.clone();
        let settings = self.settings.clone();
        let focus = self.focus.clone();
        let blink = self.blink;
        let timings = self.timings.clone();
        let preedit = self.ime.preedit_text().map(str::to_owned);
        canvas(
            |_, _, _| {},
            move |bounds, _, w, cx| {
                w.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
                let grid = grid.borrow();
                mouse::listen(view.clone(), g, bounds, grid.size, w);
                let drawn = paint::draw(&grid, g, bounds, &settings, blink, w, cx).and_then(|()| {
                    preedit.as_deref().map_or(Ok(()), |p| {
                        preedit::draw(p, &grid, g, bounds, &settings, w, cx)
                    })
                });
                if let Err(e) = drawn {
                    let view = view.clone();
                    cx.defer(move |cx| {
                        view.update(cx, |v, cx| {
                            // Painting goes on under a failure's strip: say it once.
                            if v.fatal.is_none() {
                                v.fatal = Some(e);
                                cx.notify()
                            }
                        })
                    });
                } else if let (Some(t), Some(f)) = (&timings, grid.focus) {
                    t.painted(f, w)
                }
            },
        )
        .size_full()
    }
}
impl EditorWindow {
    /// The notice strip over the bottom rows, if a notice is showing.
    fn strip(&mut self, fill: u32, cx: &mut Context<Self>) -> Option<Div> {
        let shown = self
            .message()
            .filter(|m| self.dismissed.as_ref() != Some(m));
        let Some(message) = shown else {
            self.pointer.strip.area().set(None);
            return None;
        };
        let area = self.pointer.strip.area();
        Some(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .p_2()
                .gap_2()
                .flex()
                .bg(rgb(fill))
                // Records where the strip is: the window's mouse listeners keep its
                // clicks from the editor (`mouse::strip`; GPUI would run both).
                .child(
                    canvas(
                        move |b, _, _| area.set(Some(mouse::strip_rect(b))),
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(div().flex_1().child(message))
                .child(
                    div()
                        .id("copy-message")
                        .cursor_pointer()
                        .child("Copy")
                        .on_click(cx.listener(|v, _, _, cx| {
                            if let Some(m) = v.message() {
                                v.write_clipboard(m, cx);
                            }
                        })),
                )
                .child(
                    div()
                        .id("dismiss-message")
                        .cursor_pointer()
                        .child("Dismiss")
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.dismissed = v.message();
                            cx.notify();
                        })),
                ),
        )
    }
}
impl Render for EditorWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Err(e) = self.icons.borrow_mut().install(w) {
            self.notice = Some(format!("window icon: {e}"));
        }
        let palette = self.grid.borrow().palette();
        let mut root = div()
            .id("editor")
            .relative()
            .size_full()
            .bg(rgb(palette.base))
            .text_color(rgb(palette.text))
            .overflow_hidden()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::down))
            .on_key_up(cx.listener(Self::up))
            .on_drop(cx.listener(|v, paths: &ExternalPaths, _, cx| v.dropped(paths.paths(), cx)));
        // After a failure or a take-over the last frame stays under the strip (#1016); only
        // a window that never had one shows nothing.
        let shown = self.fatal.is_none() || self.grid.borrow().size.0 != 0;
        if shown {
            match paint::geometry(&self.settings, w) {
                Ok(g) => {
                    if self.fatal.is_none() {
                        let b = w.viewport_size();
                        let dims = g.cells(b.width.into(), b.height.into());
                        if let Some((cols, rows)) = metrics::resize_to_send(self.sent_size, dims) {
                            self.sent_size = Some(dims);
                            self.send(Client::Resize { cols, rows }, cx);
                        }
                    }
                    root = root.child(self.surface(g, cx));
                }
                Err(e) => {
                    self.fatal.get_or_insert(e);
                }
            }
        }
        if self.fatal.is_none() && self.grid.borrow().size.0 == 0 {
            let text = if self.started.elapsed() < Duration::from_secs(3) {
                "Starting strop in WSL…"
            } else {
                "Still waiting for WSL…"
            };
            root = root.child(
                div()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(palette.muted()))
                    .child(text),
            );
        }
        if let Some(strip) = self.strip(palette.strip(), cx) {
            root = root.child(strip);
        }
        root
    }
}
fn main() {
    let crashed = crash::startup();
    let mut args = std::env::args_os().skip(1);
    let operand = args.next();
    let invalid = args.next().is_some() || operand.as_deref() == Some(std::ffi::OsStr::new("-"));
    let (settings, mut notice) = match platform::settings_file().and_then(|p| Settings::load(&p)) {
        Ok(c) => (c, None),
        Err(e) => (Settings::default(), Some(e)),
    };
    if let Some(line) = crashed {
        notice = Some(notice.map_or(line.clone(), |n| format!("{n}; {line}")));
    }
    let timings =
        std::env::var_os("STROP_GUI_TIMINGS").and_then(|p| {
            match timings::Timings::open(p.into()) {
                Ok(t) => Some(Rc::new(t)),
                Err(e) => {
                    notice = Some(format!("timings: {e}"));
                    None
                }
            }
        });
    let (tx, rx, pace) = clipboard::wire();
    let (events, updates) = async_channel::bounded(4);
    let clipboard = clipboard::Clipboard::new(tx.clone(), pace, events.clone());
    let supervisor = (!invalid).then(|| session::start(settings.clone(), operand, rx, events));
    let icon_owner = Rc::new(RefCell::new(platform::Icons::default()));
    let icons = icon_owner.clone();
    gpui_platform::application().run(move |cx| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1000.), px(720.)), cx);
        let opening = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("strop".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |w, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    w.focus(&focus, cx);
                    let mut settings = settings;
                    if !w
                        .text_system()
                        .all_font_names()
                        .iter()
                        .any(|f| f.eq_ignore_ascii_case(&settings.font))
                    {
                        notice = Some(format!("unknown font {:?}; using Consolas", settings.font));
                        settings.font = "Consolas".into();
                    }
                    let mut view = EditorWindow {
                        settings: Rc::new(settings),
                        icons,
                        grid: Rc::default(),
                        focus,
                        keys: Keys::default(),
                        ime: Ime::default(),
                        pointer: mouse::Pointer::default(),
                        tx: (!invalid).then_some(tx),
                        clipboard,
                        blink: true,
                        sent_size: None,
                        notice,
                        dismissed: None,
                        started: Instant::now(),
                        fatal: invalid.then(|| "expected zero or one file operand (not -)".into()),
                        closing: false,
                        timings,
                    };
                    view.connect(w, cx, updates);
                    view
                })
            },
        );
        cx.spawn(async move |cx| {
            if let Err(e) = opening.await {
                eprintln!("open strop window: {e}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
    // The window is closed: the session gets a short time to end, then the editor is killed.
    // A hung editor must not leave a windowless process behind (#1016).
    if let Some(s) = supervisor {
        s.shut_down(session::GRACE, session::AFTER_KILL);
    }
}
