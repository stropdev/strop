//! Command-line parsing. File operands remain OsString/PathBuf end to end.
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use strop_server::{
    config::ThemeId,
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
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        parse_with_log(args.iter().map(OsString::from).collect(), None)
    }

    #[test]
    fn replay_and_export_never_open_a_second_log() {
        for command in ["replay", "export"] {
            assert!(parse(&["--log", command, "session.jsonl"]).is_err());
            let args = vec![command.into(), "session.jsonl".into()];
            assert!(parse_with_log(args, Some("out.jsonl".into())).is_err());
        }
        let empty = parse_with_log(Vec::new(), Some(OsString::new())).unwrap();
        assert_eq!(empty.trace_path, None);
    }

    #[test]
    fn a_subcommand_name_is_a_file_after_the_headless_script() {
        for file in ["config", "update", "headless", "replay", "export", "compat"] {
            let options = parse(&["headless", "drive.keys", file]).unwrap();
            let Command::Headless {
                path: Some(location),
                ..
            } = options.command
            else {
                panic!("expected the file {file} in headless mode");
            };
            assert_eq!(location.local_path(), Some(std::path::Path::new(file)));
        }
    }

    #[test]
    fn version_and_theme_options_are_not_operands() {
        assert!(matches!(parse(&["-V"]).unwrap().command, Command::Version));
        let opts = parse(&["--theme", "copper-light"]).unwrap();
        assert_eq!(opts.theme, Some(ThemeId::CopperLight));
    }

    #[test]
    fn stdio_accepts_one_optional_path_but_not_stdin_or_another_mode() {
        for args in [&["--ui-stdio"][..], &["--ui-stdio", "a.rs"]] {
            assert!(matches!(
                parse(args).unwrap().command,
                Command::Edit { ui_stdio: true, .. }
            ));
        }
        for args in [
            &["--ui-stdio", "-"][..],
            &["--ui-stdio", "a", "b"],
            &["--ui-stdio", "headless", "s"],
            &["--ui-stdio", "--version"],
        ] {
            assert!(parse(args).is_err());
        }
    }

    #[test]
    fn a_dash_operand_reads_stdin() {
        assert!(matches!(
            parse(&["-"]).unwrap().command,
            Command::Edit {
                stdin: true,
                path: None,
                ..
            }
        ));
        assert!(matches!(
            parse(&["headless", "s.keys", "-"]).unwrap().command,
            Command::Headless { stdin: true, .. }
        ));
        assert!(parse(&["-", "file.txt"]).is_err());
        // after `--`, a file literally named `-`
        assert!(matches!(
            parse(&["--", "-"]).unwrap().command,
            Command::Edit {
                stdin: false,
                path: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn subcommands_map_to_their_commands() {
        assert!(matches!(parse(&["--help"]).unwrap().command, Command::Help));
        assert!(matches!(
            parse(&["compat"]).unwrap().command,
            Command::Compat
        ));
        assert!(matches!(
            parse(&["config"]).unwrap().command,
            Command::Config
        ));
        assert!(matches!(
            parse(&["update", "--check"]).unwrap().command,
            Command::Update { check_only: true }
        ));
        assert!(matches!(
            parse(&["export", "t.jsonl"]).unwrap().command,
            Command::ExportMetadata { trace } if trace.as_os_str() == "t.jsonl"
        ));
        assert!(matches!(
            parse(&["replay", "t.jsonl"]).unwrap().command,
            Command::ReplayFull { trace } if trace.as_os_str() == "t.jsonl"
        ));
        assert!(matches!(
            parse(&["replay", "--script", "t.jsonl"]).unwrap().command,
            Command::Replay { trace } if trace.as_os_str() == "t.jsonl"
        ));
        let headless = parse(&["headless", "drive.txt", "a.rs"]).unwrap();
        assert!(matches!(
            headless.command,
            Command::Headless {
                ref path,
                ..
            } if path.is_some()
        ));
    }

    #[test]
    fn an_ssh_url_is_an_ordinary_operand() {
        for url in [
            "ssh://tnawara@123.space:4343/etc/conf",
            "ssh://tnawara@123.space:4343/etc/conf:99",
        ] {
            let options = parse(&[url]).unwrap();
            assert!(
                matches!(
                    options.command,
                    Command::Edit {
                        ref path,
                        on_host: false,
                        ..
                    } if path.as_ref().is_some_and(|location| location.local_path().is_none())
                ),
                "{url}"
            );
        }
        let on_host = parse(&["--on-host", "ssh://devbox/~/app/lib.rs:12"]).unwrap();
        assert!(matches!(
            on_host.command,
            Command::Edit {
                on_host: true,
                ref path,
                ..
            } if path.as_ref().and_then(FileLocation::remote).is_some()
        ));
        for bad in [
            &["--on-host"][..],
            &["--on-host", "local.txt"],
            &["--on-host", "--ui-stdio", "ssh://devbox/a"],
            &["--on-host", "-"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn command_flags_are_refused() {
        // Commands are words; there is no flag spelling of any of them.
        for retired in [
            "--headless",
            "--script",
            "--replay",
            "--remote",
            "--bench",
            "--dump-compat",
            "--replay-script",
            "--export-metadata",
        ] {
            assert!(
                parse(&[retired, "t.jsonl"])
                    .unwrap_err()
                    .contains("unknown option"),
                "{retired}"
            );
        }
        // The default edit form with no subcommand is untouched.
        assert!(matches!(
            parse(&["-R", "a.rs:12"]).unwrap().command,
            Command::Edit { readonly: true, .. }
        ));
    }

    #[test]
    fn non_editing_commands_do_not_discard_an_editor_operand() {
        for args in [
            &["file.txt", "compat"][..],
            &["compat", "file.txt"],
            &["config", "file.txt"],
            &["--help", "-"],
            &["--version", "--", "file.txt"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
        let Command::Edit {
            path: Some(file), ..
        } = parse(&["--", "compat"]).unwrap().command
        else {
            panic!("expected to edit the literal file");
        };
        assert_eq!(file.local_path(), Some(std::path::Path::new("compat")));
    }

    fn session(args: &[&str]) -> Result<SessionCommand, String> {
        let mut words = vec!["session"];
        words.extend_from_slice(args);
        match parse(&words)?.command {
            Command::Session(command) => Ok(command),
            other => panic!("not a session command: {other:?}"),
        }
    }

    #[test]
    fn session_commands_take_a_name_and_their_own_options() {
        assert!(matches!(
            session(&["serve", "work"]),
            Ok(SessionCommand::Serve { name, path: None, readonly: false }) if name == "work"
        ));
        assert!(matches!(
            session(&["serve", "work", "a.rs"]),
            Ok(SessionCommand::Serve { path: Some(_), .. })
        ));
        assert!(matches!(
            session(&["attach"]),
            Ok(SessionCommand::Attach { name, .. }) if name == DEFAULT_SESSION
        ));
        assert!(matches!(session(&["list"]), Ok(SessionCommand::List)));
        assert!(matches!(
            session(&["stop", "--force", "work"]),
            Ok(SessionCommand::Stop { name, force: true }) if name == "work"
        ));
        for refused in [
            &["serve"][..],
            &["serve", "a", "b.rs", "c.rs"],
            &["stop"],
            &["stop", "a", "b"],
            &["list", "x"],
            &["attach", "a", "--force"],
            &["serve", "a", "--force"],
            &["stop", "a", "--readonly"],
            &["nonsense"],
            &[],
        ] {
            assert!(session(refused).is_err(), "{refused:?}");
        }
        let options = parse(&["session", "serve", "w", "--bridge-log=wire"]).unwrap();
        assert_eq!(options.bridge_log, Some("wire".into()));
    }

    #[test]
    fn session_options_are_recognised_and_unknown_ones_refused() {
        for flag in ["--readonly", "-R"] {
            assert!(
                matches!(
                    session(&["serve", "w", flag]),
                    Ok(SessionCommand::Serve { readonly: true, .. })
                ),
                "{flag}"
            );
        }
        let refused = session(&["serve", "w", "--bogus"]).unwrap_err();
        assert!(
            refused.contains("unknown session option: --bogus"),
            "{refused}"
        );
        // A lone `-` is a word (a file operand), not an option.
        let dash = session(&["attach", "w", "-"]);
        assert!(
            matches!(&dash, Ok(SessionCommand::Attach { path: Some(_), .. })),
            "{dash:?}"
        );
    }

    #[test]
    fn session_is_a_command_only_where_a_command_may_start() {
        // After a headless script, `session` is the file operand.
        let options = parse(&["headless", "s.txt", "session"]).unwrap();
        assert!(matches!(
            options.command,
            Command::Headless { path: Some(_), .. }
        ));
        // After another command or an operand it is an operand too, which
        // those refuse; it never turns into a session command.
        for args in [
            &["export", "t.jsonl", "session"][..],
            &["file.txt", "session"],
            &["file.txt", "session", "list"],
        ] {
            let refused = parse(args).unwrap_err();
            assert!(!refused.contains("session"), "{args:?}: {refused}");
        }
    }

    #[test]
    fn a_file_named_session_is_still_a_file_after_a_separator() {
        let options = parse(&["--", "session"]).unwrap();
        assert!(matches!(
            options.command,
            Command::Edit { path: Some(_), .. }
        ));
    }
}
