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

/// `log` is `STROP_LOG`: `--log` without the flag.
pub(super) fn parse(args: Vec<OsString>, log: Option<PathBuf>) -> Result<Options, String> {
    let mut args = args.into_iter().peekable();
    let mut line = CommandLine {
        trace_path: log.filter(|path| !path.as_os_str().is_empty()),
        ..CommandLine::default()
    };
    let mut positional = false;
    while let Some(argument) = args.next() {
        if !positional {
            if argument == "--" {
                positional = true;
                continue;
            }
            if line.path_option(&argument)?
                || line.option(&argument, &mut args)?
                || line.subcommand(&argument, &mut args)?
            {
                continue;
            }
            let text = argument.to_string_lossy();
            if text.starts_with('-') {
                return Err(format!("unknown option: {text}"));
            }
        }
        let file = FileLocation::parse(argument, positional).map_err(|error| error.to_string())?;
        if line.operand.replace(file).is_some() {
            return Err("only one file or directory operand is supported".into());
        }
    }
    line.finish()
}

type Arguments = std::iter::Peekable<std::vec::IntoIter<OsString>>;

/// What the words said so far, before they are held against each other.
#[derive(Default)]
struct CommandLine {
    trace_path: Option<PathBuf>,
    bridge_log: Option<PathBuf>,
    frames: Option<PathBuf>,
    /// `--log-content`.
    log_content: bool,
    readonly: bool,
    initial_line: Option<location::LineIndex>,
    theme: Option<ThemeId>,
    ui_stdio: bool,
    on_host: bool,
    /// `-`.
    stdin: bool,
    headless: bool,
    script: Option<PathBuf>,
    /// `replay --script`: extract the input of this trace.
    replay: Option<PathBuf>,
    /// Every other command that is a word of its own.
    command: Option<Command>,
    operand: Option<FileLocation>,
}

impl CommandLine {
    /// `--log=PATH` and its like, whose path need not be text.
    fn path_option(&mut self, argument: &OsStr) -> Result<bool, String> {
        for (option, slot) in [
            ("--log=", &mut self.trace_path),
            ("--bridge-log=", &mut self.bridge_log),
            ("--frames=", &mut self.frames),
        ] {
            let Some(path) = argument.as_bytes().strip_prefix(option.as_bytes()) else {
                continue;
            };
            if path.is_empty() {
                return Err(format!("{option} requires a nonempty path"));
            }
            *slot = Some(OsStr::from_bytes(path).into());
            return Ok(true);
        }
        Ok(false)
    }

    fn option(&mut self, argument: &OsStr, args: &mut Arguments) -> Result<bool, String> {
        let text = argument.to_string_lossy();
        if let Some(line) = text.strip_prefix('+') {
            if self.initial_line.is_some() {
                return Err(location::LocationError::DuplicateLine.to_string());
            }
            self.initial_line =
                Some(location::parse_line(line).map_err(|error| error.to_string())?);
            return Ok(true);
        }
        match text.as_ref() {
            "--ui-stdio" => self.ui_stdio = true,
            "--on-host" => self.on_host = true,
            "--theme" => self.theme = Some(theme(args.next())?),
            "-" => self.stdin = true,
            "--help" | "-h" => self.command = Some(Command::Help),
            "--version" | "-V" => self.command = Some(Command::Version),
            "--readonly" | "-R" => self.readonly = true,
            "--log" => self.trace_path = Some("strop-log.jsonl".into()),
            "--log-content" => self.log_content = true,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// A command's name is a file's once another command, or for some a file, came before it.
    fn subcommand(&mut self, argument: &OsStr, args: &mut Arguments) -> Result<bool, String> {
        if self.command.is_some() || self.headless || self.replay.is_some() {
            return Ok(false);
        }
        let text = argument.to_string_lossy();
        match text.as_ref() {
            "headless" => {
                self.headless = true;
                self.script = args
                    .next_if(|value| !value.to_string_lossy().starts_with('-'))
                    .map(PathBuf::from);
                return Ok(true);
            }
            "replay" => {
                let (extract_script, trace) = parse_replay(args)?;
                if extract_script {
                    self.replay = Some(trace);
                } else {
                    self.command = Some(Command::ReplayFull { trace });
                }
                return Ok(true);
            }
            "export" => {
                let trace = args.next().ok_or("export requires a trace file")?.into();
                self.command = Some(Command::ExportMetadata { trace });
                return Ok(true);
            }
            "compat" => {
                self.command = Some(Command::Compat);
                return Ok(true);
            }
            _ if self.operand.is_some() => return Ok(false),
            _ => {}
        }
        self.command = Some(match text.as_ref() {
            "config" => Command::Config,
            "update" => Command::Update {
                check_only: args.next_if(|argument| argument == "--check").is_some(),
            },
            "session" => {
                let (session, log) = parse_session(args)?;
                self.bridge_log = log.or(self.bridge_log.take());
                Command::Session(session)
            }
            "ctl" => Command::Ctl(parse_ctl(args)?),
            _ => return Ok(false),
        });
        Ok(true)
    }

    /// Refuse the combinations that mean nothing.
    fn check(&self) -> Result<(), String> {
        let commanded = self.command.is_some() || self.replay.is_some();
        let local = self.operand.as_ref().and_then(FileLocation::local_path);
        let refused = if self.ui_stdio
            && (self.stdin || local.is_some_and(|path| path == std::path::Path::new("-")))
        {
            "--ui-stdio reserves stdin for the protocol; `-` is not an operand"
        } else if self.ui_stdio && (commanded || self.headless || self.on_host) {
            "conflicting launch modes"
        } else if self.on_host && (commanded || self.headless || self.stdin) {
            "--on-host is only valid with an ssh:// URL"
        } else if self.on_host
            && self
                .operand
                .as_ref()
                .and_then(FileLocation::remote)
                .is_none()
        {
            "--on-host requires an ssh:// URL operand"
        } else if self.stdin && self.operand.is_some() {
            "`-` reads the buffer from stdin; give no file operand with it"
        } else {
            return Ok(());
        };
        Err(refused.into())
    }

    /// Refuse the options that this command does not use.
    fn check_recording(&self, operand: Option<&FileLocation>) -> Result<(), String> {
        let commanded = self.command.is_some() || self.replay.is_some();
        let refused = if self.log_content && self.trace_path.is_none() {
            "--log-content requires --log or STROP_LOG"
        } else if commanded && (operand.is_some() || self.stdin) {
            "this command does not take an editor file or stdin operand"
        } else if matches!(
            &self.command,
            Some(Command::ReplayFull { .. } | Command::ExportMetadata { .. })
        ) && (self.trace_path.is_some() || self.log_content)
        {
            // Replay/export consume exactly one trace file and never record one.
            "replay/export take exactly one trace and record no log; unset STROP_LOG"
        } else if self.frames.is_some() && !self.headless {
            "--frames= is only valid with headless"
        } else {
            return Ok(());
        };
        Err(refused.into())
    }

    fn finish(mut self) -> Result<Options, String> {
        self.check()?;
        let path = match (self.operand.take(), self.initial_line) {
            (Some(file), line) => Some(file.with_line(line).map_err(|error| error.to_string())?),
            (None, Some(_)) => return Err(location::LocationError::MissingPath.to_string()),
            (None, None) => None,
        };
        self.check_recording(path.as_ref())?;
        let command = match (self.command, self.replay, self.headless) {
            (Some(command), None, false) => command,
            (None, Some(trace), false) => Command::Replay { trace },
            (None, None, true) => Command::Headless {
                script: self.script.ok_or("headless requires a script path")?,
                path,
                readonly: self.readonly,
                stdin: self.stdin,
                frames: self.frames,
            },
            (None, None, false) => Command::Edit {
                ui_stdio: self.ui_stdio,
                on_host: self.on_host,
                path,
                readonly: self.readonly,
                stdin: self.stdin,
            },
            _ => return Err("conflicting launch modes".into()),
        };
        Ok(Options {
            command,
            trace_path: self.trace_path,
            content: if self.log_content {
                ContentPolicy::Full
            } else {
                ContentPolicy::Metadata
            },
            bridge_log: self.bridge_log,
            theme: self.theme,
        })
    }
}

fn theme(value: Option<OsString>) -> Result<ThemeId, String> {
    let value = value.ok_or("--theme requires a palette name; see --help")?;
    let value = value
        .to_str()
        .ok_or("--theme requires a UTF-8 palette name")?;
    ThemeId::from_name(value)
        .ok_or_else(|| format!("unknown theme {value:?}; choose {}", ThemeId::choices()))
}

/// `replay [--script] TRACE`: the default is the full forensic replay;
/// --script extracts the headless reproduction script instead.
fn parse_replay(args: &mut Arguments) -> Result<(bool, PathBuf), String> {
    let mut extract_script = false;
    let mut trace = None;
    for argument in args {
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
    Ok((extract_script, trace.ok_or("replay requires a trace file")?))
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
