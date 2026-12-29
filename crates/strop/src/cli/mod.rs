//! Command-line parsing. File operands remain OsString/PathBuf end to end.
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use strop_server::{
    config::ThemeId,
    ctl::CtlOpenDisposition,
    location::{self, FileLocation},
    recording::ContentPolicy,
};

#[derive(Debug)]
pub(super) enum Command {
    Edit {
        ui_stdio: bool,
        on_host: bool,
        path: Option<FileLocation>,
        readonly: bool,
        /// `strop -`: the buffer is stdin (streamed until EOF).
        stdin: bool,
    },
    Headless {
        script: PathBuf,
        path: Option<FileLocation>,
        readonly: bool,
        /// `-`: the initial buffer is stdin, read whole.
        stdin: bool,
        /// `--frames=FILE`: write one JSON cell-grid line per `frame` directive (#1173).
        frames: Option<PathBuf>,
    },
    Replay {
        trace: PathBuf,
    },
    /// `replay TRACE`: full forensic replay of a complete full-content
    /// capture (R11). Distinct from `replay --script` input extraction.
    ReplayFull {
        trace: PathBuf,
    },
    /// `export TRACE`: positive-projection privacy export;
    /// explicitly not replayable.
    ExportMetadata {
        trace: PathBuf,
    },
    /// `session serve | attach | list | stop` (docs/specs/bridge.md, "Detach and reattach").
    Session(SessionCommand),
    /// `ctl open | collect | reload | status` over the UNIX control socket (#1179).
    Ctl(CtlCommand),
    Help,
    Version,
    Compat,
    Config,
    Update {
        check_only: bool,
    },
}
/// The name `session attach` uses without one.
const DEFAULT_SESSION: &str = "default";

#[derive(Debug)]
pub(super) enum SessionCommand {
    /// Run a session in this process until the editor quits.
    Serve {
        name: String,
        path: Option<FileLocation>,
        readonly: bool,
    },
    /// Connect stdin and stdout to a session, starting it when none runs.
    Attach {
        name: String,
        path: Option<FileLocation>,
    },
    List,
    Stop {
        name: String,
        force: bool,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum CtlCommand {
    Open {
        target: OsString,
        disposition: CtlOpenDisposition,
    },
    Collect {
        title: Option<String>,
    },
    Reload,
    Status,
}

#[derive(Debug)]
pub(super) struct Options {
    pub(super) command: Command,
    pub(super) trace_path: Option<PathBuf>,
    pub(super) content: ContentPolicy,
    /// `--bridge-log=FILE`: the wire log of `--ui-stdio` (docs/specs/bridge.md).
    pub(super) bridge_log: Option<PathBuf>,
    /// `--theme NAME`: session-start palette override over the
    /// config file's `theme` knob.
    pub(super) theme: Option<ThemeId>,
}

pub(super) fn parse(args: Vec<OsString>) -> Result<Options, String> {
    parse_with_log(args, std::env::var_os("STROP_LOG"))
}

fn parse_with_log(args: Vec<OsString>, log: Option<OsString>) -> Result<Options, String> {
    let mut args = args.into_iter().peekable();
    let mut trace_path = log.filter(|p| !p.is_empty()).map(PathBuf::from);
    let mut content = ContentPolicy::Metadata;
    let mut readonly = false;
    let mut initial_line = None;
    let mut theme = None;
    let mut headless = false;
    let mut ui_stdio = false;
    let mut on_host = false;
    let mut bridge_log = None;
    let mut frames_path = None;
    let mut script = None;
    let mut replay = None;
    let mut operand = None;
    let mut command = None;
    let mut positional = false;
    let mut stdin = false;
    while let Some(argument) = args.next() {
        if !positional {
            if let Some(path) = argument.as_bytes().strip_prefix(b"--log=") {
                if path.is_empty() {
                    return Err("--log= requires a nonempty path".into());
                }
                trace_path = Some(OsStr::from_bytes(path).into());
                continue;
            }
            if let Some(path) = argument.as_bytes().strip_prefix(b"--bridge-log=") {
                if path.is_empty() {
                    return Err("--bridge-log= requires a nonempty path".into());
                }
                bridge_log = Some(OsStr::from_bytes(path).into());
                continue;
            }
            if let Some(path) = argument.as_bytes().strip_prefix(b"--frames=") {
                if path.is_empty() {
                    return Err("--frames= requires a nonempty path".into());
                }
                frames_path = Some(OsStr::from_bytes(path).into());
                continue;
            }
            let text = argument.to_string_lossy();
            if let Some(line) = text.strip_prefix('+') {
                if initial_line.is_some() {
                    return Err(location::LocationError::DuplicateLine.to_string());
                }
                initial_line = Some(location::parse_line(line).map_err(|error| error.to_string())?);
                continue;
            }
            match text.as_ref() {
                "--ui-stdio" => {
                    ui_stdio = true;
                    continue;
                }
                "--on-host" => {
                    on_host = true;
                    continue;
                }
                "--theme" => {
                    let value = args
                        .next()
                        .ok_or("--theme requires a palette name; see --help")?;
                    let value = value
                        .to_str()
                        .ok_or("--theme requires a UTF-8 palette name")?;
                    theme = Some(ThemeId::from_name(value).ok_or_else(|| {
                        format!("unknown theme {value:?}; choose {}", ThemeId::choices())
                    })?);
                    continue;
                }
                "--" => {
                    positional = true;
                    continue;
                }
                "-" => {
                    stdin = true;
                    continue;
                }
                "--help" | "-h" => {
                    command = Some(Command::Help);
                    continue;
                }
                "--version" | "-V" => {
                    command = Some(Command::Version);
                    continue;
                }
                "--readonly" | "-R" => {
                    readonly = true;
                    continue;
                }
                "--log" => {
                    trace_path = Some("strop-log.jsonl".into());
                    continue;
                }
                "--log-content" => {
                    content = ContentPolicy::Full;
                    continue;
                }
                "config"
                    if command.is_none() && !headless && replay.is_none() && operand.is_none() =>
                {
                    command = Some(Command::Config);
                    continue;
                }
                "update"
                    if command.is_none() && !headless && replay.is_none() && operand.is_none() =>
                {
                    let check_only = args.peek().is_some_and(|arg| arg == "--check");
                    if check_only {
                        args.next();
                    }
                    command = Some(Command::Update { check_only });
                    continue;
                }
                "headless" if command.is_none() && !headless && replay.is_none() => {
                    headless = true;
                    if args
                        .peek()
                        .is_some_and(|value| !value.to_string_lossy().starts_with('-'))
                    {
                        script = args.next().map(PathBuf::from);
                    }
                    continue;
                }
                "replay" if command.is_none() && !headless && replay.is_none() => {
                    // `strop replay [--script] TRACE`: the default is the
                    // full forensic replay; --script extracts the headless
                    // reproduction script instead.
                    let mut extract_script = false;
                    let mut trace = None;
                    for argument in args.by_ref() {
                        let text = argument.to_string_lossy();
                        if text == "--script" && trace.is_none() {
                            extract_script = true;
                            continue;
                        }
                        if text.starts_with('-') {
                            return Err(format!("unknown replay option: {text}"));
                        }
                        if trace.replace(argument.into()).is_some() {
                            return Err("replay takes exactly one trace file".into());
                        }
                    }
                    let trace = trace.ok_or("replay requires a trace file")?;
                    if extract_script {
                        replay = Some(trace);
                    } else {
                        command = Some(Command::ReplayFull { trace });
                    }
                    continue;
                }
                "export" if command.is_none() && !headless && replay.is_none() => {
                    let trace = args.next().ok_or("export requires a trace file")?.into();
                    command = Some(Command::ExportMetadata { trace });
                    continue;
                }
                "session"
                    if command.is_none() && !headless && replay.is_none() && operand.is_none() =>
                {
                    let (session, log) = parse_session(args.by_ref())?;
                    bridge_log = log.or(bridge_log);
                    command = Some(Command::Session(session));
                    continue;
                }
                "ctl"
                    if command.is_none() && !headless && replay.is_none() && operand.is_none() =>
                {
                    command = Some(Command::Ctl(parse_ctl(args.by_ref())?));
                    continue;
                }
                "compat" if command.is_none() && !headless && replay.is_none() => {
                    command = Some(Command::Compat);
                    continue;
                }
                _ => {}
            }
            if text.starts_with('-') {
                return Err(format!("unknown option: {text}"));
            }
        }
        let file = FileLocation::parse(argument, positional).map_err(|error| error.to_string())?;
        if operand.replace(file).is_some() {
            return Err("only one file or directory operand is supported".into());
        }
    }
    if ui_stdio
        && (stdin
            || operand
                .as_ref()
                .and_then(FileLocation::local_path)
                .is_some_and(|p| p == std::path::Path::new("-")))
    {
        return Err("--ui-stdio reserves stdin for the protocol; `-` is not an operand".into());
    }
    if ui_stdio && (command.is_some() || replay.is_some() || headless || on_host) {
        return Err("conflicting launch modes".into());
    }
    if on_host && (command.is_some() || replay.is_some() || headless || stdin) {
        return Err("--on-host is only valid with an ssh:// URL".into());
    }
    if on_host && operand.as_ref().and_then(FileLocation::remote).is_none() {
        return Err("--on-host requires an ssh:// URL operand".into());
    }
    if stdin && operand.is_some() {
        return Err("`-` reads the buffer from stdin; give no file operand with it".into());
    }
    let operand = match (operand, initial_line) {
        (Some(file), line) => Some(file.with_line(line).map_err(|error| error.to_string())?),
        (None, Some(_)) => return Err(location::LocationError::MissingPath.to_string()),
        (None, None) => None,
    };
    if content == ContentPolicy::Full && trace_path.is_none() {
        return Err("--log-content requires --log or STROP_LOG".into());
    }
    if (command.is_some() || replay.is_some()) && (operand.is_some() || stdin) {
        return Err("this command does not take an editor file or stdin operand".into());
    }
    // Replay/export consume exactly one trace file and never record one.
    if matches!(
        &command,
        Some(Command::ReplayFull { .. } | Command::ExportMetadata { .. })
    ) && (trace_path.is_some() || content == ContentPolicy::Full)
    {
        return Err(
            "replay/export take exactly one trace and record no log; unset STROP_LOG".into(),
        );
    }
    if frames_path.is_some() && !headless {
        return Err("--frames= is only valid with headless".into());
    }
    let command = match (command, replay, headless) {
        (Some(command), None, false) => command,
        (None, Some(trace), false) => Command::Replay { trace },
        (None, None, true) => Command::Headless {
            script: script.ok_or("headless requires a script path")?,
            path: operand,
            readonly,
            stdin,
            frames: frames_path,
        },
        (None, None, false) => Command::Edit {
            ui_stdio,
            on_host,
            path: operand,
            readonly,
            stdin,
        },
        _ => return Err("conflicting launch modes".into()),
    };
    Ok(Options {
        command,
        trace_path,
        content,
        bridge_log,
        theme,
    })
}

/// The words after `ctl`: `open [--split|--vsplit|--tab] <file[:line[:col]]>`,
/// `collect [--title NAME]`, `reload`, `status` (#1179).
fn parse_ctl(mut args: impl Iterator<Item = OsString>) -> Result<CtlCommand, String> {
    let sub = args
        .next()
        .ok_or("ctl requires a subcommand: open, collect, reload, or status")?;
    match sub.to_string_lossy().as_ref() {
        "status" => {
            if let Some(extra) = args.next() {
                return Err(format!(
                    "ctl status takes no arguments: {}",
                    extra.to_string_lossy()
                ));
            }
            Ok(CtlCommand::Status)
        }
        "reload" => {
            if let Some(extra) = args.next() {
                return Err(format!(
                    "ctl reload takes no arguments: {}",
                    extra.to_string_lossy()
                ));
            }
            Ok(CtlCommand::Reload)
        }
        "open" => {
            let mut disposition = CtlOpenDisposition::Current;
            let mut target = None;
            let mut positional = false;
            for arg in args {
                let text = arg.to_string_lossy();
                if !positional {
                    match text.as_ref() {
                        "--" => {
                            positional = true;
                            continue;
                        }
                        "--split" => {
                            disposition = CtlOpenDisposition::Split;
                            continue;
                        }
                        "--vsplit" => {
                            disposition = CtlOpenDisposition::VSplit;
                            continue;
                        }
                        "--tab" => {
                            disposition = CtlOpenDisposition::Tab;
                            continue;
                        }
                        other if other.starts_with('-') => {
                            return Err(format!("unknown ctl open option: {other}"));
                        }
                        _ => {}
                    }
                }
                if target.replace(arg).is_some() {
                    return Err("ctl open takes exactly one file operand".into());
                }
            }
            let target = target.ok_or("ctl open requires a file[:line[:col]] operand")?;
            Ok(CtlCommand::Open {
                target,
                disposition,
            })
        }
        "collect" => {
            let mut title = None;
            while let Some(arg) = args.next() {
                let text = arg.to_string_lossy();
                if text == "--title" {
                    let value = args.next().ok_or("ctl collect --title requires a name")?;
                    title = Some(value.to_string_lossy().into_owned());
                } else if let Some(rest) = text.strip_prefix("--title=") {
                    if rest.is_empty() {
                        return Err("ctl collect --title= requires a nonempty name".into());
                    }
                    title = Some(rest.to_owned());
                } else {
                    return Err(format!("unknown ctl collect argument: {text}"));
                }
            }
            Ok(CtlCommand::Collect { title })
        }
        other => Err(format!(
            "unknown ctl subcommand {other:?}; choose open, collect, reload, or status"
        )),
    }
}

/// The words after `session`: `serve NAME [FILE]`, `attach [NAME] [FILE]`, `list`,
/// `stop NAME [--force]`; `serve` also takes `--readonly` and `--bridge-log=FILE`.
fn parse_session(
    args: impl Iterator<Item = OsString>,
) -> Result<(SessionCommand, Option<PathBuf>), String> {
    let (mut force, mut readonly, mut log) = (false, false, None);
    let mut words = Vec::new();
    for argument in args {
        let text = argument.to_string_lossy();
        if let Some(path) = argument.as_bytes().strip_prefix(b"--bridge-log=") {
            if path.is_empty() {
                return Err("--bridge-log= requires a nonempty path".into());
            }
            log = Some(PathBuf::from(OsStr::from_bytes(path)));
        } else if text == "--force" {
            force = true;
        } else if text == "--readonly" || text == "-R" {
            readonly = true;
        } else if text.starts_with('-') && text != "-" {
            return Err(format!("unknown session option: {text}"));
        } else {
            words.push(argument);
        }
    }
    let mut words = words.into_iter();
    let verb = words
        .next()
        .ok_or("session requires serve, attach, list or stop")?;
    let name = |word: Option<OsString>| -> Result<String, String> {
        let word = word.ok_or("session commands need a session name")?;
        word.to_str()
            .map(str::to_owned)
            .ok_or_else(|| "a session name is UTF-8".to_owned())
    };
    let file = |words: std::vec::IntoIter<OsString>| -> Result<Option<FileLocation>, String> {
        let mut files = words.map(|word| FileLocation::parse(word, false));
        let first = files
            .next()
            .transpose()
            .map_err(|error| error.to_string())?;
        if files.next().is_some() {
            return Err("a session opens one file when it starts; open more with :e".into());
        }
        Ok(first)
    };
    let command = match verb.to_string_lossy().as_ref() {
        "serve" => SessionCommand::Serve {
            name: name(words.next())?,
            path: file(words)?,
            readonly,
        },
        "attach" => SessionCommand::Attach {
            name: match words.next() {
                Some(word) => name(Some(word))?,
                None => DEFAULT_SESSION.to_owned(),
            },
            path: file(words)?,
        },
        "list" if words.len() == 0 => SessionCommand::List,
        "stop" if words.len() == 1 => SessionCommand::Stop {
            name: name(words.next())?,
            force,
        },
        other => return Err(format!("unknown or incomplete session command: {other}")),
    };
    let options_fit = match &command {
        SessionCommand::Serve { .. } => !force,
        SessionCommand::Stop { .. } => !readonly && log.is_none(),
        SessionCommand::Attach { .. } | SessionCommand::List => {
            !force && !readonly && log.is_none()
        }
    };
    if !options_fit {
        return Err("that option does not belong to this session command".into());
    }
    Ok((command, log))
}

#[cfg(test)]
mod tests;
