//! The session server (`strop session serve`, #405; docs/specs/bridge.md, "Detach and
//! reattach"): one editor that outlives its clients, one client at a time, over a Unix socket
//! that speaks the bridge protocol. This module is the loop; `accept` has the listeners,
//! `conn` what a connection's threads say, `client` the other `session` commands.
mod accept;
mod client;
mod conn;
mod paths;

use super::{
    clipboard::Clipboard,
    copy::Copier,
    final_bye, paint, publish_frame,
    seam::{self, Arc, AtomicBool},
    transport::{AckSlot, Writer},
    GridHost,
};
use crate::{
    editor::{
        events::{Notice, Refused, Request, RequestSender},
        Editor,
    },
    Session, Step,
};
pub use accept::{AlreadyRunning, Bound};
pub use client::{attach, connect_session, list, probe, stop, Listed, Probe, StopOutcome};
use conn::{spawn_reader, Control, Event, Gate, Leave, Negotiated, Notifier, ReaderParts};
pub use paths::SessionDir;
use ratatui::{backend::TestBackend, Terminal};
use std::{io, net::Shutdown, os::unix::net::UnixStream, path::PathBuf, sync::mpsc, thread};
use strop_bridge::{frames::Frames, Agreed, Bye, ByeKind};
use strop_host::cap::{unix_seconds, HostCaps};
use tauten::cap::MonotonicClock;

/// The attached client, if any.
struct Attached {
    number: u64,
    writer: Writer,
    ack: AckSlot,
    frames: Frames,
    agreed: Agreed,
    /// The copy going out to this client, if any.
    copier: Copier,
    gate: Arc<Gate>,
    stream: UnixStream,
}

struct Loop {
    session: Session,
    requests: RequestSender,
    clipboard: Clipboard,
    events: mpsc::Receiver<Event>,
    notify: Notifier,
    terminal: Terminal<TestBackend>,
    attached: Option<Attached>,
    /// A client that finished its handshake and waits for the displaced one's reader to be
    /// out of the editor's way.
    waiting: Option<Negotiated>,
    /// Gates of displaced clients, until their readers are quiet.
    retiring: Vec<Arc<Gate>>,
    host: GridHost,
    started: u64,
    ctl: Option<crate::ctl::CtlServer>,
}

/// Run `editor` as session `bound`: accept clients one after another until the editor quits
/// (or `strop session stop`), keep running while none is attached, then settle accepted
/// writes and tell the attached client `Bye(Quit)`. `log_base` names the wire logs, one per
/// connection (`BASE.1`, `BASE.2`, ...).
pub(crate) fn serve_session(
    mut editor: Editor,
    bound: Bound,
    log_base: Option<PathBuf>,
    caps: &HostCaps,
) -> io::Result<()> {
    let clipboard = Clipboard::new(caps.clock);
    // No client yet: a clipboard read fails at once instead of waiting for an answer.
    clipboard.close()?;
    editor.set_clipboard_source(Box::new(clipboard.clone()));
    let ctl = bound
        .socket()
        .parent()
        .and_then(|p| p.parent())
        .and_then(|base| crate::ctl::CtlDir::at(&base.join("ctl"), caps.files).ok())
        .and_then(|dir| {
            crate::ctl::CtlServer::bind(&dir, bound.name(), Some(bound.name().to_owned())).ok()
        });
    if let Some(ref ctl) = ctl {
        editor.set_ctl_socket(Some(ctl.socket_path().to_path_buf()));
    }
    let (session, requests) = Session::live(editor, caps);
    let (tx, events) = mpsc::channel();
    let stopping = Arc::new(AtomicBool::new(false));
    let notify = Notifier::new(tx);
    let accept_threads = bound.serve(notify.clone(), log_base, stopping.clone())?;
    let mut server = Loop {
        session,
        requests,
        clipboard,
        events,
        notify,
        terminal: Terminal::new(TestBackend::new(80, 24))?,
        attached: None,
        waiting: None,
        retiring: Vec::new(),
        host: GridHost::new(caps.clock),
        started: unix_seconds(caps.wall_clock),
        ctl,
    };
    let result = server.run();
    // The session no longer takes clients: a new one is refused, not queued.
    bound.close(&stopping);
    accept_threads.join();
    let Loop {
        session,
        clipboard,
        attached,
        ..
    } = server;
    let close = clipboard.close();
    let settle = session.shutdown();
    let result = result.and(close).and(settle);
    let Some(attached) = attached else {
        return result;
    };
    let bye = final_bye(&result);
    result.and(attached.writer.finish(bye))
}

impl Loop {
    fn run(&mut self) -> io::Result<()> {
        self.host.update(self.session.host_outputs())?;
        while !self.host.quit {
            self.events()?;
            if let Some(ref ctl) = self.ctl {
                if ctl.drain(&mut self.session) {
                    self.host.update(self.session.host_outputs())?;
                }
            }
            self.activate();
            if self.host.quit {
                break;
            }
            match self.before_turns() {
                Ok(true) => {}
                // The client has not read what was sent: nothing is applied until it does.
                Ok(false) => {
                    thread::park();
                    continue;
                }
                Err(error) => {
                    self.lose(&error);
                    continue;
                }
            }
            let link = self
                .attached
                .as_mut()
                .map(|a| (&mut a.writer, &mut a.copier));
            let end = self.host.run_turns(&mut self.session, link)?;
            if self.host.quit {
                break;
            }
            if std::mem::take(&mut self.host.detach) {
                self.displace(Bye::new(ByeKind::Detached, "detached"));
            }
            if let Some((cols, rows)) = self.session.take_resize() {
                self.terminal.backend_mut().resize(cols, rows);
                self.host.repaint = true;
            }
            if self.attached.is_some() {
                self.paint()?;
                if let Err(error) = self.publish() {
                    self.lose(&error);
                }
            }
            // A copy still going out is one chunk per turn: no sleeping through it.
            let copying = self.attached.as_ref().is_some_and(|a| a.copier.busy());
            if end == Step::Idle && !copying {
                self.idle()?;
            }
        }
        Ok(())
    }

    /// What the threads have to say, in the order they said it.
    fn events(&mut self) -> io::Result<()> {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Negotiated(next) => self.take_over(next),
                Event::Left { conn, how } => self.left(conn, how),
                Event::Control { command, reply } => {
                    let text = self.control(command)?;
                    // A missing or stalled writer must not veto shutdown.
                    if reply.send(text, self.host.quit).is_err() {
                        debug_assert!(self.host.quit, "only shutdown waits for the writer");
                    }
                    if self.host.quit {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// A new client finished its handshake. The one attached, and one still waiting, are told
    /// `Bye(Detached, "attached elsewhere")` and closed (`DETACH` rule 3).
    fn take_over(&mut self, next: Negotiated) {
        #[cfg(not(feature = "mutant-takeover-wrong-kind"))]
        let elsewhere = || Bye::new(ByeKind::Detached, "attached elsewhere");
        #[cfg(feature = "mutant-takeover-wrong-kind")]
        let elsewhere = || Bye::new(ByeKind::Quit, "attached elsewhere");
        self.displace(elsewhere());
        if let Some(before) = self.waiting.replace(next) {
            farewell(before, elsewhere(), self.host.clock);
        }
    }

    /// Attach the waiting client once no displaced client's reader is still passing a request
    /// on: nothing of the old connection can then arrive after the new one's `Resize`.
    fn activate(&mut self) {
        self.retiring.retain(|gate| !gate.quiet());
        if self.waiting.is_none() || !self.retiring.is_empty() {
            return;
        }
        if let Some(next) = self.waiting.take() {
            // A client that fails to attach is lost, the session is not.
            if let Err(error) = self.attach(next) {
                self.lose(&error);
            }
        }
    }

    fn attach(&mut self, next: Negotiated) -> io::Result<()> {
        let Negotiated {
            stream,
            transport,
            number,
        } = next;
        let (input, log, agreed) = transport.into_parts();
        let writer = Writer::over(log.clone(), self.host.clock, stream.try_clone()?)?;
        let (gate, ack) = (Gate::new(), AckSlot::new());
        let chunks = agreed
            .capabilities
            .contains(&strop_bridge::Capability::ClipboardChunks);
        let can_read_clipboard = !agreed
            .capabilities
            .contains(&strop_bridge::Capability::Osc52Clipboard)
            || agreed
                .capabilities
                .contains(&strop_bridge::Capability::ClipboardRead);
        self.clipboard.reopen(chunks, can_read_clipboard)?;
        // The editor sees a `Focus`, and the client's own `Resize` after it (`DETACH` rule 2).
        self.requests
            .send(Request::Focus(true))
            .map_err(|Refused| io::Error::other("the editor is gone"))?;
        spawn_reader(ReaderParts {
            number,
            input,
            log,
            requests: self.requests.clone(),
            clipboard: self.clipboard.clone(),
            ack: ack.clone(),
            gate: gate.clone(),
            notify: self.notify.clone(),
            detach_agreed: agreed
                .capabilities
                .contains(&strop_bridge::Capability::Detach),
            open_agreed: agreed
                .capabilities
                .contains(&strop_bridge::Capability::Open),
        })?;
        self.attached = Some(Attached {
            number,
            writer,
            ack,
            // A new connection has no acknowledged grid: its first frame is full.
            frames: Frames::default(),
            agreed,
            copier: Copier::new(chunks),
            gate,
            stream,
        });
        Ok(())
    }
}

impl Loop {
    /// Detach the attached client with `bye` as the server's last message to it. Its reader
    /// is cut off at the gate; the farewell drains in the background for at most 2 s, so the
    /// editor never waits for a client that does not read (`DETACH` rule 3).
    fn displace(&mut self, bye: Bye) {
        let Some(old) = self.attached.take() else {
            return;
        };
        #[cfg(not(feature = "mutant-stale-input"))]
        old.gate.revoke();
        #[cfg(not(feature = "mutant-stale-input"))]
        self.retiring.push(old.gate);
        // A read it was asked fails as if unanswered; its id is never used again.
        drop(self.clipboard.close());
        let Attached { writer, stream, .. } = old;
        drop(
            seam::Builder::new()
                .name("strop-session-farewell".into())
                .spawn(move || {
                    drop(writer.finish_polling(bye));
                    #[cfg(not(feature = "mutant-stale-input"))]
                    drop(stream.shutdown(Shutdown::Both));
                    #[cfg(feature = "mutant-stale-input")]
                    drop(stream);
                }),
        );
    }

    /// The attached connection failed: it is told why, and the session goes on.
    fn lose(&mut self, error: &io::Error) {
        self.displace(Bye::new(ByeKind::Failed, error.to_string()));
    }

    fn left(&mut self, conn: u64, how: Leave) {
        if self.attached.as_ref().is_none_or(|a| a.number != conn) {
            return;
        }
        match how {
            // Nobody to tell: the window is gone.
            Leave::Gone => {
                self.displace_silently();
            }
            Leave::Detach => self.displace(Bye::new(ByeKind::Detached, "detached")),
            Leave::Failed(error) => self.lose(&error),
        }
    }

    /// Detach a client that has vanished: nothing is sent, the socket is closed.
    fn displace_silently(&mut self) {
        if let Some(old) = self.attached.take() {
            old.gate.revoke();
            self.retiring.push(old.gate);
            drop(self.clipboard.close());
            drop(old.stream.shutdown(Shutdown::Both));
        }
    }

    /// `strop session list | stop`. A stop is `:qa` (refused while a buffer is modified or a
    /// terminal runs) or, with `--force`, the editor quitting whatever it holds.
    fn control(&mut self, command: Control) -> io::Result<String> {
        Ok(match command {
            Control::Status => format!(
                "pid={} started={} attached={}",
                std::process::id(),
                self.started,
                u8::from(self.attached.is_some())
            ),
            Control::Stop { force } => {
                let request = if force { Request::Quit } else { Request::Close };
                self.host.update(self.session.apply_event(request)?)?;
                if self.host.quit {
                    "ok".to_owned()
                } else {
                    format!("refused: {}", self.session.editor().message())
                }
            }
        })
    }

    /// What the connection owes before the editor takes more turns: its output drained, its
    /// acknowledgement taken, its clipboard read asked. `false`: the client has not read yet.
    fn before_turns(&mut self) -> io::Result<bool> {
        let Some(a) = self.attached.as_mut() else {
            return Ok(true);
        };
        if !a.writer.flush()? {
            return Ok(false);
        }
        if let Some(seq) = a.ack.take() {
            a.frames.acknowledge(seq)?;
        }
        if self.clipboard.service(&mut a.writer, &mut a.copier)? {
            self.host.update(
                self.session
                    .apply_event(Request::Notice(Notice::ClipboardUnavailable))?,
            )?;
        }
        Ok(true)
    }

    fn paint(&mut self) -> io::Result<()> {
        let Some(a) = self.attached.as_mut() else {
            return Ok(());
        };
        if let Some(due) = self.session.frame_due(self.host.clock.now()) {
            let grid = paint(&mut self.session, &mut self.terminal, &self.host, &a.agreed)?;
            a.frames.offer(grid, std::mem::take(&mut self.host.repaint));
            self.session.painted(due, self.host.clock.now());
        }
        Ok(())
    }

    fn publish(&mut self) -> io::Result<()> {
        let Some(a) = self.attached.as_mut() else {
            return Ok(());
        };
        a.frames
            .send_next(|frame| publish_frame(&mut a.writer, frame))?;
        a.copier.pump(&mut a.writer)?;
        a.writer.flush().map(drop)
    }

    /// Nothing is queued: wake a retiring completion provider, then sleep. Detached, no
    /// frame is due and nothing but that provider sets a deadline (`SESS-12`).
    fn idle(&mut self) -> io::Result<()> {
        let idle = if self.attached.is_some() {
            self.session.idle(self.host.clock.now())?
        } else {
            self.session.idle_detached()?
        };
        if let Some(woken) = idle.woken {
            self.host.update(woken)?;
            if self.host.quit {
                return Ok(());
            }
        }
        match idle.wait {
            Some(wait) => thread::park_timeout(wait),
            None => thread::park(),
        }
        Ok(())
    }
}

/// A client that was negotiated and never attached: told why, then closed.
fn farewell(client: Negotiated, bye: Bye, clock: MonotonicClock) {
    let Negotiated {
        stream, transport, ..
    } = client;
    let (_, log, _) = transport.into_parts();
    drop(
        seam::Builder::new()
            .name("strop-session-farewell".into())
            .spawn(move || {
                if let Ok(writer) = stream.try_clone().and_then(|s| Writer::over(log, clock, s)) {
                    drop(writer.finish_polling(bye));
                }
                drop(stream.shutdown(Shutdown::Both));
            }),
    );
}
