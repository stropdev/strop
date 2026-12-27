//! Editor ownership of terminal sessions (0090 §4, Neovim's model). A
//! terminal is a live buffer: every published frame lands in the
//! document, NORMAL views follow output while their cursor sits on the
//! last line, and TERMINAL mode hands every key to the child. The PTY
//! runs in-process for local sessions and on the namespace's admitted
//! worker for remote ones; this state holds bounded service handles and
//! the installed frame, and emulation/presentation stay engine-owned.
pub(crate) mod actions;
mod input;
mod lifecycle;
mod presentation;
mod privacy;
#[cfg(any(test, feature = "test-support"))]
pub(super) mod seam;
#[cfg(test)]
mod tests;
use super::{Editor, Pane};
use std::{collections::HashMap, sync::Arc};
use strop_core::id::DocumentId;
use strop_terminal::{
    model::{Frame, Geometry, Phase, SessionId},
    port::{Host, Session, Unavailable},
};

#[derive(Debug, Clone)]
pub struct TerminalDocument {
    pub session: SessionId,
    /// The launched command or shell, independent of child-reported titles.
    pub(crate) program: String,
    /// Immutable admitted launch identity. Shell titles and reported cwd never mutate it.
    pub launch: strop_workspace::ResourceLocation,
    /// The published frame whose projection is the buffer's text — the
    /// one generation every view of the document reads.
    pub frame: Option<Arc<Frame>>,
}

/// The view a terminal buffer left behind when the user switched away
/// (0090 §4: re-entry restores cursor and viewport, never 1:1).
/// Positions are stream bytes — `origin + byte` — so a frame whose
/// scrollback moved on still maps them to the same content.
#[derive(Debug, Clone, Copy)]
struct SavedView {
    head: u64,
    top: u64,
    /// The cursor was on the last line (or the view was in TERMINAL
    /// mode): re-entry keeps following output.
    following: bool,
}

struct Entry {
    document: DocumentId,
    phase: Phase,
    service: Option<Box<dyn Session>>,
    launch: strop_workspace::ResourceLocation,
    title: Option<String>,
    geometry: Geometry,
    keyboard: u8,
    view: Option<SavedView>,
    /// The theme the session started with, and the one it should now have: a
    /// change while the start ticket is open reaches the session on arrival.
    started_theme: strop_core::theme::ThemeId,
    theme: strop_core::theme::ThemeId,
    /// The start ticket has ended (also true in a replay, which holds no
    /// session): until then input waits here, in order, and is written to
    /// the child when the session attaches.
    attached: bool,
    queued: Vec<strop_core::frontend_input::Input>,
    queued_bytes: usize,
    /// The ticket of the session's whole life, from the start that attached it to the update that
    /// retired it. It is pending only while the service owes something (scheduler.md).
    stream: Option<strop_core::worker::WorkerId>,
}

/// What a session still starting will hold for the child: bounded, so a
/// start that never ends cannot grow without limit.
const QUEUED_INPUTS: usize = 256;
const QUEUED_BYTES: usize = 64 * 1024;
struct Prefix {
    session: SessionId,
    focus: u64,
    press: strop_core::frontend_input::KeyEvent,
    release: Option<strop_core::frontend_input::KeyEvent>,
}
pub(crate) struct State {
    entries: HashMap<SessionId, Entry>,
    tx: TerminalTx,
    parked: Parked,
    prefix: Option<Prefix>,
    focused: bool,
    pub capture: bool,
    pub keyboard: u8,
    /// The last issued session number. Sessions number from 1 per editor
    /// (0088 U12): the number is what `term://…//N:` shows, and it never
    /// repeats, so a stale record can never bind to a later launch.
    last_session: u64,
    /// Where sessions start: the presentation installs the I/O crate's
    /// host; until it does, none can (#532).
    host: Arc<dyn Host>,
    /// The shell job whose output buffer has the focus, and every shell job in flight with what
    /// it was asked: shell commands are terminal-like output sessions (`E-term`, #501).
    pub(crate) shell_focus: Option<strop_core::worker::WorkerId>,
    pub(crate) shell_requests:
        HashMap<strop_core::worker::WorkerId, crate::editor::shell::ShellIntent>,
}
/// The terminal services' way onto the scheduler's channel: a wake for
/// one session, coalesced downstream like any hint.
#[derive(Clone)]
pub(crate) struct TerminalTx(crate::effect::EngineSender<super::events::EngineEvent>);

impl TerminalTx {
    pub(crate) fn wake(&self, session: SessionId) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(
            &self.0,
            super::events::EngineEvent::Terminal(session),
        )
    }

    pub(crate) fn finished(&self, done: TerminalDone) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(
            &self.0,
            super::events::EngineEvent::TerminalJob(Box::new(done)),
        )
    }
}

/// Which terminal ticket ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum TerminalJobKind {
    Start,
    Stop,
}

/// One terminal ticket's outcome. The live session is not part of it: it
/// never reaches the tape, and travels in [`State::parked`] instead, so a
/// replay (which launches nothing) records and reads only this.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct TerminalDone {
    pub(crate) request: strop_core::worker::WorkerId,
    pub(crate) session: SessionId,
    pub(crate) kind: TerminalJobKind,
    pub(crate) outcome: strop_core::worker::Outcome<()>,
}

/// Sessions in flight between a job's thread and the reducer.
pub(crate) type Parked = Arc<parking_lot::Mutex<HashMap<SessionId, Box<dyn Session>>>>;

impl State {
    pub(crate) fn new(events: crate::effect::EngineSender<super::events::EngineEvent>) -> Self {
        Self {
            entries: HashMap::new(),
            tx: TerminalTx(events),
            parked: Parked::default(),
            prefix: None,
            capture: false,
            focused: true,
            keyboard: 0,
            last_session: 0,
            host: Arc::new(Unavailable),
            shell_focus: None,
            shell_requests: HashMap::new(),
        }
    }
}
impl State {
    pub(crate) fn live(&self) -> bool {
        self.entries.values().any(|entry| entry.phase.live())
    }
    /// Live sessions, for the `:qa` notice.
    pub(crate) fn live_count(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.phase.live())
            .count()
    }
    /// The next per-editor session number; `None` once the space is spent.
    fn next_session(&mut self) -> Option<SessionId> {
        self.last_session = self.last_session.checked_add(1)?;
        Some(SessionId::new(self.last_session))
    }
}

/// Neovim's buffer name for a terminal: `term://{cwd}//{N}:{program}`,
/// where `N` is the per-editor session number (there is no pid for a
/// remote child) and `program` is the launched command or shell.
pub(crate) fn terminal_name(
    session: SessionId,
    launch: &strop_workspace::ResourceLocation,
    program: &str,
) -> String {
    let directory = match launch.filesystem {
        strop_workspace::Filesystem::Local => {
            strop_workspace::directory::display_path(&launch.path)
        }
        _ => launch.label(),
    };
    format!(
        "term://{directory}//{}:{}",
        session.get(),
        strop_core::layout::printable_text(program)
    )
}

impl Editor {
    pub fn terminal_document(&self, document: DocumentId) -> Option<&TerminalDocument> {
        match &self.doc(document).source {
            super::DocumentSource::Terminal(terminal) => Some(terminal),
            _ => None,
        }
    }
    pub fn terminal_input_active(&self) -> bool {
        self.panes
            .get(self.active_pane)
            .is_some_and(|pane| self.terminal_view_input(pane))
    }
    pub fn terminal_view_input(&self, pane: &Pane) -> bool {
        pane.terminal_input
            && self.terminal_document(pane.doc).is_some_and(|document| {
                self.terminals
                    .entries
                    .get(&document.session)
                    .is_some_and(|entry| entry.phase.live())
            })
    }
    /// The installed frame: the latest publication for a live session,
    /// the final one for an exited session.
    pub fn terminal_frame(&self, document: DocumentId) -> Option<&Arc<Frame>> {
        self.terminal_document(document)?.frame.as_ref()
    }
    #[doc(hidden)]
    pub fn terminal_phase(&self, document: DocumentId) -> Option<&Phase> {
        let terminal = self.terminal_document(document)?;
        Some(&self.terminals.entries.get(&terminal.session)?.phase)
    }
    pub(crate) fn terminal_launch_location(
        &self,
        document: DocumentId,
    ) -> Option<&strop_workspace::ResourceLocation> {
        let terminal = self.terminal_document(document)?;
        Some(&self.terminals.entries.get(&terminal.session)?.launch)
    }
}

/// The frame half of `terminal_fixture`, factored so tests can publish a
/// later revision through the real update path.
#[cfg(any(test, feature = "test-support"))]
fn fixture_frame(
    session: SessionId,
    theme: strop_core::theme::ThemeId,
    rows: &[(&str, strop_terminal::model::Style)],
    revision: u64,
    origin: u64,
) -> Arc<Frame> {
    use strop_terminal::model::{Cell, Cursor, CursorShape, Palette, ProjectedRow, Row, Style};
    use unicode_width::UnicodeWidthChar;
    let display_width = |text: &str| {
        text.chars()
            .map(|ch| UnicodeWidthChar::width(ch).unwrap_or(1))
            .sum::<usize>()
    };
    let columns = rows
        .iter()
        .map(|(text, _)| display_width(text))
        .max()
        .unwrap_or(1);
    let geometry = Geometry {
        columns: columns.max(1) as u16,
        rows: rows.len().max(1) as u16,
        revision,
    };
    let mut projected = Vec::with_capacity(rows.len());
    let mut projection = String::new();
    for (text, style) in rows {
        let mut padded = (*text).to_owned();
        let mut cells: Vec<Cell> = Vec::with_capacity(columns);
        for (index, ch) in text.char_indices() {
            let end = (index + ch.len_utf8()) as u32;
            let width = UnicodeWidthChar::width(ch).unwrap_or(1).clamp(1, 2) as u8;
            cells.push(Cell {
                end,
                width,
                style: *style,
            });
            for _ in 1..width {
                cells.push(Cell {
                    end,
                    width: 0,
                    style: *style,
                });
            }
        }
        while cells.len() < columns {
            padded.push(' ');
            cells.push(Cell {
                end: padded.len() as u32,
                width: 1,
                style: Style::default(),
            });
        }
        let absolute_start = origin + projection.len() as u64;
        projection.push_str(&padded);
        projection.push('\n');
        projected.push(ProjectedRow {
            absolute_start,
            row: Arc::new(Row {
                text: padded,
                cells,
                wrapped: false,
            }),
        });
    }
    let frame = Arc::new(Frame {
        session,
        revision,
        geometry,
        alternate: false,
        cursor: Cursor {
            column: 0,
            row: 0,
            visible: true,
            blinking: false,
            shape: CursorShape::Block,
        },
        palette: Arc::new(Palette::for_theme(theme)),
        history_rows: 0,
        available_history_rows: 0,
        history_limited: false,
        origin,
        rows: projected.into(),
        projection: ropey::Rope::from_str(&projection),
    });
    frame.validate().unwrap();
    frame
}

#[cfg(any(test, feature = "test-support"))]
impl Editor {
    /// A synthetic terminal with one styled frame and no PTY — the
    /// deterministic shape journeys and surface goldens drive (0065).
    /// Rows are (text, style) pairs mapped like the VT projection: wide
    /// clusters get a continuation cell and every row is space-padded to
    /// the geometry, as `read_row` produces.
    pub fn terminal_fixture(
        &mut self,
        rows: &[(&str, strop_terminal::model::Style)],
        phase: Phase,
    ) -> DocumentId {
        self.terminal_fixture_at(
            strop_workspace::ResourceLocation::local(self.cwd.clone()),
            rows,
            phase,
        )
    }

    /// A synthetic terminal with an explicit immutable launch identity.
    pub fn terminal_fixture_at(
        &mut self,
        launch: strop_workspace::ResourceLocation,
        rows: &[(&str, strop_terminal::model::Style)],
        phase: Phase,
    ) -> DocumentId {
        let session = self.terminals.next_session().unwrap();
        let frame = fixture_frame(session, self.view.presentation.theme, rows, 1, 0);
        let geometry = frame.geometry;
        let mut buffer = strop_core::Buffer::from_snapshot(frame.projection.clone());
        buffer.name = Some(terminal_name(session, &launch, "sh"));
        let mut document = super::Document::output(buffer);
        document.source = super::DocumentSource::Terminal(Box::new(TerminalDocument {
            session,
            launch: launch.clone(),
            program: "sh".into(),
            frame: Some(frame),
        }));
        let id = self.docs.try_insert(document).unwrap();
        self.terminals.entries.insert(
            session,
            Entry {
                document: id,
                phase,
                service: None,
                launch,
                title: None,
                geometry,
                keyboard: 0,
                view: None,
                started_theme: self.view.presentation.theme,
                theme: self.view.presentation.theme,
                attached: true,
                queued: Vec::new(),
                queued_bytes: 0,
                stream: None,
            },
        );
        self.switch_to(id);
        id
    }

    pub fn terminal_fixture_publish(
        &mut self,
        document: DocumentId,
        rows: &[(&str, strop_terminal::model::Style)],
    ) {
        let Some(source) = self.terminal_document(document) else {
            return;
        };
        let session = source.session;
        let Some((revision, origin)) = source
            .frame
            .as_ref()
            .map(|frame| (frame.revision.saturating_add(1), frame.origin))
        else {
            return;
        };
        let Some(phase) = self
            .terminals
            .entries
            .get(&session)
            .map(|entry| entry.phase.clone())
        else {
            return;
        };
        self.apply_terminal_update(strop_terminal::model::Update {
            session,
            phase,
            frame: Some(fixture_frame(
                session,
                self.view.presentation.theme,
                rows,
                revision,
                origin,
            )),
            effects: Vec::new(),
            acknowledged_input: 0,
            warning: None,
        });
    }

    /// End a fixture session with an exit code, through the real update path.
    pub fn terminal_fixture_exit(&mut self, document: DocumentId, code: i32) {
        let Some(session) = self
            .terminal_document(document)
            .map(|source| source.session)
        else {
            return;
        };
        self.apply_terminal_update(strop_terminal::model::Update {
            session,
            phase: Phase::Exited {
                code: Some(code),
                signal: None,
            },
            frame: None,
            effects: Vec::new(),
            acknowledged_input: 0,
            warning: None,
        });
    }

    /// Publish a child-reported title for a fixture session, through the real update path.
    pub fn terminal_fixture_title(&mut self, document: DocumentId, title: impl Into<String>) {
        let Some(session) = self
            .terminal_document(document)
            .map(|source| source.session)
        else {
            return;
        };
        let Some(phase) = self
            .terminals
            .entries
            .get(&session)
            .map(|entry| entry.phase.clone())
        else {
            return;
        };
        self.apply_terminal_update(strop_terminal::model::Update {
            session,
            phase,
            frame: None,
            effects: vec![strop_terminal::model::Effect::Title(title.into())],
            acknowledged_input: 0,
            warning: None,
        });
    }
}
