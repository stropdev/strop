//! Prepare one editor for the terminal, a bridge or a headless script.
//! The presentation supplies the parsed operand and options, never an editor.
pub mod location;
mod system_clipboard;

use crate::{config, editor, engine_session, headless, ui_stdio, Bound, Session, Transport};
use editor::events::RequestSender;
use location::FileLocation;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use strop_core::{theme::ThemeId, Buffer};
use strop_engine::files;

pub struct Startup {
    pub path: Option<FileLocation>,
    pub readonly: bool,
    pub stdin: bool,
    pub theme: Option<ThemeId>,
}

/// `Start` precedes raw mode, but the event lanes connect only once the
/// physical terminal is ready. Keep the editor private between those steps.
pub struct TerminalStartup(editor::Editor);

impl TerminalStartup {
    pub fn connect(self) -> (Session, RequestSender) {
        Session::live(self.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Driver {
    Terminal,
    Bridge,
    Headless,
}

impl Startup {
    pub fn terminal(self) -> io::Result<TerminalStartup> {
        self.live(Driver::Terminal).map(TerminalStartup)
    }

    fn live(self, driver: Driver) -> io::Result<editor::Editor> {
        let Initial {
            mut editor,
            open,
            message,
        } = self.prepare(driver)?;
        editor.trace_state();
        if let Some(message) = message {
            editor.set_message(message);
        }
        if editor.tape().observes() {
            editor
                .tape()
                .seed(&editor::trace::seed::Seed::capture(&editor)?)?;
        }
        let tick = editor.tape().sample_tick();
        editor.recorded_action(
            editor::trace::drive::Action::Start { open, watch: true },
            tick,
        )?;
        Ok(editor)
    }

    fn prepare(self, driver: Driver) -> io::Result<Initial> {
        let mut initial = initial_editor(
            self.path.as_ref(),
            self.readonly,
            driver == Driver::Headless && self.stdin,
        )?;
        let editor = &mut initial.editor;
        let (configuration, error) = config::load();
        editor.set_theme(self.theme.unwrap_or(configuration.theme));
        editor.set_config(configuration);
        editor.reresolve_indents();
        editor.set_state_dir(state_root());
        initial.message = initial.message.or(error);
        if driver == Driver::Headless {
            if let Some(message) = initial.message.take() {
                editor.set_message(message);
            }
        } else {
            if self.stdin {
                editor.adopt_stdin();
            } else if self.path.is_none() {
                if let Err(error) = engine_session::restore(editor) {
                    editor.set_message(format!("session restore failed: {error}"));
                }
            }
            editor.load_recent_files();
            if !self.stdin && self.path.is_none() {
                editor.populate_welcome_last_here();
            }
        }
        apply_initial_line(editor, self.path.and_then(|location| location.line));
        Ok(initial)
    }
}

/// The bridge has negotiated its transport before the editor starts.
pub fn serve(startup: Startup, transport: Transport) -> io::Result<()> {
    ui_stdio::serve(startup.live(Driver::Bridge)?, transport)
}

/// The socket is bound before the editor starts, even for a stale session.
pub fn serve_session(startup: Startup, bound: Bound, log_base: Option<PathBuf>) -> io::Result<()> {
    let mut editor = startup.live(Driver::Bridge)?;
    editor.set_in_session(true);
    ui_stdio::serve_session(editor, bound, log_base)
}

/// Headless owns the script's seed and `Start`, including an optional `buffer` directive.
pub fn run_script(
    startup: Startup,
    script: &str,
    cols: u16,
    rows: u16,
    out: &mut dyn Write,
    frames_out: Option<&mut dyn Write>,
) -> io::Result<()> {
    let initial = startup.prepare(Driver::Headless)?;
    headless::run_script(
        initial.editor,
        script,
        cols,
        rows,
        out,
        initial.open,
        frames_out,
    )
}

fn initial_editor(
    location: Option<&FileLocation>,
    readonly: bool,
    read_stdin: bool,
) -> io::Result<Initial> {
    let local = location.and_then(FileLocation::local_path);
    let directory = local.filter(|path| path.is_dir());
    if directory.is_some() && location.is_some_and(|location| location.line.is_some()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a line location requires a file, not a directory",
        ));
    }
    if let Some(directory) = directory {
        std::env::set_current_dir(directory)?;
    }
    // The file goes through the guarded read `:e` uses (plan 0108 H6):
    // a device, FIFO or undecodable file is refused with `:e`'s message
    // and the editor starts on an empty buffer.
    let (mut buffer, refusal) = match local.filter(|_| directory.is_none()) {
        Some(path) => match editor::io::open_startup_file(
            strop_host::fs::local_fs_port(),
            std::env::current_dir()?.join(path),
        ) {
            Ok(buffer) => (buffer, None),
            Err(refusal) => (Buffer::from_text(""), Some(refusal)),
        },
        None if read_stdin => {
            // Headless consumes stdin before admission; the TUI streams it.
            let mut bytes = Vec::new();
            io::stdin().lock().read_to_end(&mut bytes)?;
            let mut buffer = Buffer::from_text(&String::from_utf8_lossy(&bytes));
            buffer.name = Some("stdin".into());
            (buffer, None)
        }
        None => (Buffer::from_text(""), None),
    };
    if readonly {
        buffer.set_readonly(strop_core::ReadonlyReason::Command);
    }
    let mut editor = editor_in_process_cwd(buffer);
    editor.set_clipboard_source(Box::new(system_clipboard::SystemClipboard));
    let open = startup_open(location, readonly, directory.map(|_| editor.cwd()));
    Ok(Initial {
        editor,
        open,
        message: refusal,
    })
}

/// Where session state lives, resolved once at live startup. Replay receives
/// this value in the seed; trust access does not imply automatic session
/// restoration or persistence.
fn state_root() -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".local/state"))
        })
}

/// An editor rooted at the process directory (project-wide: pickers walk
/// it, LSP and git resolve against it). The engine does not read the
/// environment, so the server does.
pub(crate) fn editor_in_process_cwd(buffer: Buffer) -> editor::Editor {
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let state_dir = state_root();
    let caps = strop_host::cap::mint_host_caps(state_dir.as_deref(), Some(&cwd));
    let _fs_caps =
        strop_host::fs::cap::FsCaps::new(caps.state_dir.clone(), caps.workspace_dir.clone());
    let mut editor = editor::Editor::new_in(buffer, cwd);
    editor.set_worker_runtime(strop_host::worker::runtime());
    editor.set_process_port(strop_host::process::port());
    editor.set_local_fs(strop_host::fs::local_fs_port());
    editor.set_lsp_host(strop_host::lsp::host_port());
    editor.set_trace_sink(strop_host::trace::global_events());
    editor.set_tape_sink(strop_host::trace::global_sink());
    editor.set_picker_io(std::sync::Arc::new(strop_host::picker::LocalPickerIo));
    editor.set_clock(std::sync::Arc::new(strop_host::cap::SystemClock::new(
        caps.monotonic_clock,
    )));
    editor.set_host_env(strop_engine::effect::HostEnv {
        home: std::env::var_os("HOME").map(std::path::PathBuf::from),
        path: std::env::var_os("PATH"),
        data_home: std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
    });
    // Git's libgit2 and `git` process live in the I/O crate; the engine only knows the port.
    crate::git::install_with_caps(&mut editor, caps.wall_clock, caps.git_subprocess);
    // Remote OpenSSH/SFTP transport lives in `strop-remote` behind `RemotePort` (#1177).
    editor.set_remote_port(strop_remote::RemoteClient::new().into_port());
    editor
}

/// What the command line opens before the editor starts.
struct Initial {
    editor: editor::Editor,
    /// The deferred open, for a remote operand or a local directory.
    open: Option<editor::trace::drive::StartupOpen>,
    /// The operand refusal, or a configuration warning if the open succeeded.
    message: Option<String>,
}

/// A directory or remote operand opens on `Start`; a local file is
/// already the initial buffer.
fn startup_open(
    location: Option<&FileLocation>,
    readonly: bool,
    directory: Option<&std::path::Path>,
) -> Option<editor::trace::drive::StartupOpen> {
    if let Some(directory) = directory {
        return Some(editor::trace::drive::StartupOpen {
            target: files::FileTarget::Local(directory.to_path_buf()),
            intent: editor::io::OpenIntent::Browse,
        });
    }
    let location = location?;
    let intent = match location.path {
        files::FileTarget::Remote(_) => match location.line {
            Some(line) => editor::io::OpenIntent::AtLine { line, readonly },
            None => editor::io::OpenIntent::Switch { readonly },
        },
        files::FileTarget::Local(_) => return None,
    };
    Some(editor::trace::drive::StartupOpen {
        target: location.path.clone(),
        intent,
    })
}

fn apply_initial_line(editor: &mut editor::Editor, line: Option<strop_core::id::LineIndex>) {
    if let Some(line) = line {
        let line = line.get().min(editor.buf().last_content_line());
        editor.set_head(editor.buf().line_start(line));
        editor.run_motion("^");
    }
}
