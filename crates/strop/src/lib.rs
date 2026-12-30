//! strop: native terminal editing and the same editor in the scripted driver.
//! The `strop` binary only calls [`run`]; the development binary `strop-dev`
//! (speed scenarios) drives the same headless and render paths.
#![deny(unreachable_pub)]
mod cli;
mod ctl_command;
mod on_host;
mod session_command;
pub mod terminal;
mod update;

pub use strop_server::mint_host_caps;
use strop_server::{
    config::{self, ThemeId},
    recording, HostCaps, ProcessEnv, Startup,
};

use std::error::Error;
use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

/// The whole program: argument parsing, the editor and its exit status.
pub fn run(arguments: Vec<OsString>, caps: &HostCaps) -> ExitCode {
    match launch(arguments, caps) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("strop: {error}");
            ExitCode::FAILURE
        }
    }
}

fn launch(arguments: Vec<OsString>, caps: &HostCaps) -> Result<(), Box<dyn Error>> {
    let options = cli::parse(arguments.clone(), caps.env.log.clone())?;
    match &options.command {
        cli::Command::ReplayFull { trace } => {
            return strop_server::run_full(trace, &mut io::stdout().lock()).map_err(Into::into);
        }
        cli::Command::ExportMetadata { trace } => {
            let source = io::BufReader::new(std::fs::File::open(trace)?);
            recording::metadata(source, &mut io::stdout().lock())?;
            return Ok(());
        }
        _ => {}
    }
    recording::run(
        &arguments,
        options.trace_path.as_deref(),
        options.content,
        matches!(options.command, cli::Command::Headless { .. }),
        caps,
        || {
            execute(
                options.command,
                options.theme,
                options.bridge_log.as_deref(),
                caps,
            )
        },
    )
}

fn execute(
    command: cli::Command,
    theme_flag: Option<ThemeId>,
    bridge_log: Option<&std::path::Path>,
    caps: &HostCaps,
) -> Result<(), Box<dyn Error>> {
    match command {
        cli::Command::Help => print_help(&caps.env),
        cli::Command::Version => println!("strop {}", env!("CARGO_PKG_VERSION")),
        cli::Command::Compat => print!("{}", strop_server::compat_report()),
        cli::Command::Config => {
            let (configuration, error) = config::load(&caps.env);
            if let Some(error) = error {
                eprintln!("warning: {error}");
            }
            println!("strop config ({}):", config::path_display(&caps.env));
            print!("{}", configuration.knob_report());
        }
        cli::Command::Update { check_only } => update::update(check_only, caps.wall_clock)?,
        cli::Command::Session(command) => {
            session_command::run(command, theme_flag, bridge_log, caps)?;
        }
        cli::Command::Ctl(command) => {
            ctl_command::run(command, &caps.env)?;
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
            frames,
        } => {
            let script = std::fs::read_to_string(script)?;
            let startup = Startup {
                path,
                readonly,
                stdin,
                theme: theme_flag,
                caps: caps.clone(),
            };
            let mut frames_file = frames.map(std::fs::File::create).transpose()?;
            strop_server::run_script(
                startup,
                &script,
                100,
                30,
                &mut io::stdout().lock(),
                frames_file.as_mut().map(|f| f as &mut dyn io::Write),
            )?;
        }
        cli::Command::Edit {
            path,
            readonly,
            stdin,
            ui_stdio,
            on_host,
        } => {
            if on_host {
                let target = path
                    .as_ref()
                    .and_then(strop_server::location::FileLocation::remote)
                    .ok_or("--on-host requires an ssh:// URL operand")?;
                return on_host::run(&target, readonly, theme_flag, caps);
            }
            let wire_log = match bridge_log {
                Some(path) => {
                    strop_bridge::wirelog::WireLog::to_writer(std::fs::File::create(path)?)
                }
                None => strop_bridge::wirelog::WireLog::off(),
            };
            let bridge = ui_stdio
                .then(|| strop_server::negotiate(wire_log))
                .transpose()?;
            let startup = Startup {
                path,
                readonly,
                stdin,
                theme: theme_flag,
                caps: caps.clone(),
            };
            match bridge {
                Some(transport) => strop_server::serve(startup, transport)?,
                None => terminal::run(startup.terminal()?, caps)?,
            }
        }
    }
    io::stdout().flush()?;
    Ok(())
}

fn print_help(env: &ProcessEnv) {
    let color =
        std::io::stdout().is_terminal() && !env.no_color && env.term.as_deref() != Some("dumb");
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
                "ctl",
                "control a running editor: open, collect, reload, status",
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
                "    --on-host",
                "run strop on an ssh:// host and paint it locally",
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
