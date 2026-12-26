//! strop: native terminal editing and the same editor in the scripted driver.
//! The `strop` binary only calls [`run`]; the development binary `strop-dev`
//! (speed scenarios) drives the same headless and render paths.
#![deny(unreachable_pub)]
mod cli;
mod session_command;
mod system_clipboard;
pub mod terminal;
mod update;

use strop_engine::{config, editor, files, keymap, session};

use std::error::Error;
use std::io::{self, IsTerminal, Read, Write};
use std::process::ExitCode;
use strop_core::Buffer;
use strop_trace_io::{record_with, EventKind, TraceOptions};

/// The whole program: argument parsing, the editor and its exit status.
pub fn run() -> ExitCode {
    match launch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("strop: {error}");
            ExitCode::FAILURE
        }
    }
}

fn launch() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let options = cli::parse(arguments.clone())?;
    match &options.command {
        cli::Command::ReplayFull { trace } => {
            return strop_server::run_full(trace, &mut io::stdout().lock()).map_err(Into::into);
        }
        cli::Command::ExportMetadata { trace } => {
            let source = io::BufReader::new(std::fs::File::open(trace)?);
            strop_trace::export::metadata(source, &mut io::stdout().lock())?;
            return Ok(());
        }
        _ => {}
    }
    let trace_session = options
        .trace_path
        .as_deref()
        .map(|path| {
            strop_trace_io::start(
                path,
                TraceOptions {
                    content: options.content,
                    // a headless script has no wall time: two recordings are identical
                    clock: if matches!(options.command, cli::Command::Headless { .. }) {
                        strop_trace_io::Clock::Logical
                    } else {
                        strop_trace_io::Clock::Wall
                    },
                    ..TraceOptions::default()
                },
            )
        })
        .transpose()?;
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        record_with(EventKind::Panic, || {
            serde_json::json!({
                "message":info.to_string(), "backtrace":std::backtrace::Backtrace::force_capture().to_string(),
            })
        });
        previous_hook(info);
    }));
    record_with(EventKind::SessionStart, || {
        serde_json::json!({
            "version":env!("CARGO_PKG_VERSION"),
            "argv":arguments.iter().map(|value|value.to_string_lossy()).collect::<Vec<_>>(),
            "cwd":std::env::current_dir().ok().map(|p|p.to_string_lossy().into_owned()),
            "platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,
            "term":std::env::var("TERM").ok(), "colorterm":std::env::var("COLORTERM").ok(),
            "full_content":strop_trace_io::capture_content(),
            "terminal_content":options.terminal_capture,
            "headless":matches!(options.command, cli::Command::Headless { .. }),
        })
    });
    let result = execute(
        options.command,
        options.terminal_capture,
        options.theme,
        options.bridge_log.as_deref(),
    );
    if let Err(error) = &result {
        record_with(
            EventKind::Error,
            || serde_json::json!({"source":"application","message":error.to_string()}),
        );
    }
    record_with(
        EventKind::SessionEnd,
        || serde_json::json!({"success":result.is_ok()}),
    );
    let trace_result = trace_session.map(|session| session.finish()).transpose();
    result?;
    trace_result?;
    Ok(())
}

fn execute(
    command: cli::Command,
    terminal_capture: bool,
    theme_flag: Option<strop_core::theme::ThemeId>,
    bridge_log: Option<&std::path::Path>,
) -> Result<(), Box<dyn Error>> {
    match command {
        cli::Command::Help => print_help(),
        cli::Command::Version => println!("strop {}", env!("CARGO_PKG_VERSION")),
        cli::Command::Compat => print!("{}", keymap::compat_report()),
        cli::Command::Config => {
            let (configuration, error) = config::Config::load();
            if let Some(error) = error {
                eprintln!("warning: {error}");
            }
            println!("strop config ({}):", config_path_display());
            configuration.print_knobs();
        }
        cli::Command::Update { check_only } => update::update(check_only)?,
        cli::Command::Session(command) => {
            session_command::run(command, terminal_capture, theme_flag, bridge_log)?;
        }
        cli::Command::Replay { trace } => {
            // `strop replay --script LOG | head` closes the pipe early;
            // that is the reader being done, not an error.
            match strop_server::write_script(&trace, &mut io::stdout().lock()) {
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
                other => other?,
            }
        }
        cli::Command::ReplayFull { .. } | cli::Command::ExportMetadata { .. } => {
            return Err("replay/export must run outside live startup".into());
        }
        cli::Command::Headless {
            script,
            path,
            readonly,
            stdin,
        } => {
            let script = std::fs::read_to_string(script)?;
            let Initial {
                mut editor,
                open,
                refusal,
            } = initial_editor(&path, readonly, stdin)?;
            editor.set_terminal_capture(terminal_capture);
            editor.set_terminal_keyboard(strop_terminal::model::SUPPORTED_KEYBOARD_FLAGS)?;
            let (configuration, error) = config::Config::load();
            editor.set_theme(theme_flag.unwrap_or(configuration.theme));
            editor.set_config(configuration);
            editor.reresolve_indents();
            editor.set_state_dir(state_root());
            if let Some(message) = refusal.or(error) {
                editor.set_message(message);
            }
            apply_initial_line(
                &mut editor,
                path.as_ref().and_then(|location| location.line),
            );
            strop_server::run_script(editor, &script, 100, 30, &mut io::stdout().lock(), open)?;
        }
        cli::Command::Edit {
            path,
            readonly,
            stdin,
            ui_stdio,
        } => {
            let wire_log = match bridge_log {
                Some(path) => {
                    strop_bridge::wirelog::WireLog::to_writer(std::fs::File::create(path)?)
                }
                None => strop_bridge::wirelog::WireLog::off(),
            };
            let bridge = ui_stdio
                .then(|| strop_server::negotiate(wire_log))
                .transpose()?;
            let (mut editor, open, message) = prepared_editor(
                &path,
                readonly,
                stdin,
                terminal_capture,
                theme_flag,
                bridge.is_some(),
            )?;
            strop_server::start(&mut editor, message, open)?;
            match bridge {
                Some(transport) => strop_server::serve(editor, transport)?,
                None => terminal::run(editor)?,
            }
        }
    }
    io::stdout().flush()?;
    Ok(())
}
/// The editor, the deferred open and the message to show.
type Prepared = (
    editor::Editor,
    Option<editor::trace::drive::StartupOpen>,
    Option<String>,
);

/// The editor a live driver starts: the operand open, the settings loaded, the session
/// restored when no file was named. `bridge` is a painted-grid client (`--ui-stdio`, a
/// session server) rather than the terminal. Also what to show on the message line, and
/// the deferred open.
fn prepared_editor(
    path: &Option<cli::FileLocation>,
    readonly: bool,
    stdin: bool,
    terminal_capture: bool,
    theme_flag: Option<strop_core::theme::ThemeId>,
    bridge: bool,
) -> Result<Prepared, Box<dyn Error>> {
    let Initial {
        mut editor,
        open,
        refusal,
    } = initial_editor(path, readonly, false)?;
    editor.set_terminal_capture(terminal_capture);
    if bridge {
        editor.set_terminal_keyboard(strop_terminal::model::SUPPORTED_KEYBOARD_FLAGS)?;
    }
    let (configuration, error) = config::Config::load();
    editor.set_theme(theme_flag.unwrap_or(configuration.theme));
    editor.set_config(configuration);
    editor.reresolve_indents();
    editor.set_state_dir(state_root());
    if stdin {
        editor.adopt_stdin();
    } else if path.is_none() {
        if let Err(error) = session::restore(&mut editor) {
            editor.set_message(format!("session restore failed: {error}"));
        }
    }
    editor.load_recent_files();
    apply_initial_line(
        &mut editor,
        path.as_ref().and_then(|location| location.line),
    );
    Ok((editor, open, refusal.or(error)))
}

fn initial_editor(
    location: &Option<cli::FileLocation>,
    readonly: bool,
    read_stdin: bool,
) -> Result<Initial, Box<dyn Error>> {
    let local = location
        .as_ref()
        .and_then(|location| location.path.local_path());
    let directory = local.filter(|path| path.is_dir());
    if directory.is_some()
        && location
            .as_ref()
            .is_some_and(|location| location.line.is_some())
    {
        return Err("a line location requires a file, not a directory".into());
    }
    if let Some(directory) = directory {
        std::env::set_current_dir(directory)?;
    }
    // The file goes through the guarded read `:e` uses (plan 0108 H6):
    // a device, FIFO or undecodable file is refused with `:e`'s message
    // and the editor starts on an empty buffer.
    let (mut buffer, refusal) = match local.filter(|_| directory.is_none()) {
        Some(path) => match editor::io::open_startup_file(std::env::current_dir()?.join(path)) {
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
        refusal,
    })
}

/// The host's monotonic clock, for the work that paces itself by elapsed time.
struct SystemClock(std::time::Instant);

impl SystemClock {
    fn start() -> Self {
        Self(std::time::Instant::now())
    }
}

impl strop_core::clock::Clock for SystemClock {
    fn monotonic(&self) -> std::time::Duration {
        self.0.elapsed()
    }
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
/// environment, so the binaries do.
pub fn editor_in_process_cwd(buffer: Buffer) -> editor::Editor {
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let mut editor = editor::Editor::new_in(buffer, cwd);
    editor.set_picker_io(std::sync::Arc::new(strop_picker_io::LocalPickerIo));
    editor.set_clock(std::sync::Arc::new(SystemClock::start()));
    editor.set_host_env(strop_engine::effect::HostEnv {
        home: std::env::var_os("HOME").map(std::path::PathBuf::from),
        path: std::env::var_os("PATH"),
    });
    // Git's libgit2 and `git` process live in the I/O crate; the engine only knows the port.
    strop_server::git::install(&mut editor);
    // The terminal's PTYs and emulator live in the I/O crate, wired in by the
    // server; the engine only knows the port (#532).
    #[cfg(feature = "terminal")]
    strop_server::terminal::install(&mut editor);
    editor
}

/// What the command line opens before the editor starts.
struct Initial {
    editor: editor::Editor,
    /// The deferred open, for a remote operand or a local directory.
    open: Option<editor::trace::drive::StartupOpen>,
    /// Why the operand's file could not be opened, shown as `:e` shows it.
    refusal: Option<String>,
}

/// The open a remote operand needs at startup (a local one is the
/// initial buffer already).
fn startup_open(
    location: &Option<cli::FileLocation>,
    readonly: bool,
    directory: Option<&std::path::Path>,
) -> Option<editor::trace::drive::StartupOpen> {
    if let Some(directory) = directory {
        return Some(editor::trace::drive::StartupOpen {
            target: files::FileTarget::Local(directory.to_path_buf()),
            intent: editor::io::OpenIntent::Browse,
        });
    }
    let location = location.as_ref()?;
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

fn print_help() {
    let color = std::io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").as_deref() != Ok("dumb");
    let paint = |code: &str, text: &str| {
        if color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    };
    fn section(out: &mut String, title: &str) {
        if !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(title);
        out.push('\n');
    }
    fn usage(out: &mut String, lines: &[&str]) {
        for line in lines {
            out.push_str("  ");
            out.push_str(line);
            out.push('\n');
        }
    }
    fn rows(out: &mut String, entries: &[(&str, &str)]) {
        let width = entries
            .iter()
            .map(|(name, _)| name.len())
            .max()
            .unwrap_or(0);
        for (name, about) in entries {
            out.push_str(&format!("  {name:<width$}  {about}\n", width = width));
        }
    }
    let mut out = String::new();

    out.push_str(&paint(
        "1",
        &format!(
            "strop {} — Vim's keys. Nothing to configure.",
            env!("CARGO_PKG_VERSION")
        ),
    ));
    out.push_str("\n\nA modal terminal editor in one binary: Vim's keys, with file finding,\n");
    out.push_str("project search and replace, git and language servers built in.\n");
    section(&mut out, &paint("1", "Usage:"));
    usage(
        &mut out,
        &["strop [OPTIONS] [FILE[:LINE] | DIR | ssh://URL | -]"],
    );
    section(&mut out, &paint("1", "Commands:"));
    rows(
        &mut out,
        &[
            (
                "headless",
                "run a script of keys against a file, with no screen",
            ),
            (
                "replay",
                "show a recorded session again (--script prints its keys)",
            ),
            (
                "export",
                "strip a recording down to event types, safe to share",
            ),
            ("config", "show the config file and its current values"),
            (
                "session",
                "keep one editor running across windows: serve, attach, list, stop",
            ),
            (
                "update",
                "self-update an install.sh install (--check only checks)",
            ),
            ("compat", "print the list of Vim keys strop supports"),
        ],
    );
    section(&mut out, &paint("1", "Options:"));
    rows(
        &mut out,
        &[
            ("-R, --readonly", "open read-only"),
            ("+LINE", "initial line for FILE (or use FILE:LINE)"),
            (
                "    --ui-stdio",
                "drive a painted cell grid over stdin/stdout",
            ),
            (
                "    --theme NAME",
                "colour theme for this run; :theme lists and switches",
            ),
            (
                "    --log[=PATH]",
                "record this session for a bug report (or STROP_LOG)",
            ),
            (
                "    --log-content",
                "include file text in the recording (sensitive)",
            ),
            (
                "    --log-terminal-content",
                "also terminal keys and output",
            ),
            ("-h, --help", "print help"),
            ("-V, --version", "print version"),
        ],
    );
    out.push('\n');
    out.push_str(&paint(
        "2",
        "  Remote URL: ssh://[user@]host[:port]/absolute/path[:LINE]\n  Keys: Space ? in the editor · Themes: :theme · Config: strop config\n  Terminal needs (true colour, optional kitty keys): docs/your-terminal.md\n  Docs: https://strop.dev · https://github.com/stropdev/strop\n",
    ));
    print!("{out}");
}

fn config_path_display() -> String {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
        })
        .map(|path| path.join("strop/config.toml").display().to_string())
        .unwrap_or_else(|| "no config dir".into())
}
