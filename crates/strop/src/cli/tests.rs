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

#[test]
fn ctl_commands_and_options_parse_and_refuse_invalid_args() {
    let ctl = |args: &[&str]| -> Result<CtlCommand, String> {
        let mut full = vec!["ctl"];
        full.extend_from_slice(args);
        match parse(&full)?.command {
            Command::Ctl(cmd) => Ok(cmd),
            other => Err(format!("expected ctl, got {other:?}")),
        }
    };
    assert_eq!(ctl(&["status"]).unwrap(), CtlCommand::Status);
    assert_eq!(ctl(&["reload"]).unwrap(), CtlCommand::Reload);
    assert_eq!(
        ctl(&["open", "src/lib.rs:42:5"]).unwrap(),
        CtlCommand::Open {
            target: OsString::from("src/lib.rs:42:5"),
            disposition: CtlOpenDisposition::Current,
        }
    );
    assert_eq!(
        ctl(&["open", "--vsplit", "a.rs"]).unwrap(),
        CtlCommand::Open {
            target: OsString::from("a.rs"),
            disposition: CtlOpenDisposition::VSplit,
        }
    );
    assert_eq!(
        ctl(&["open", "--split", "a.rs"]).unwrap(),
        CtlCommand::Open {
            target: OsString::from("a.rs"),
            disposition: CtlOpenDisposition::Split,
        }
    );
    assert_eq!(
        ctl(&["open", "--tab", "--", "-weird.rs"]).unwrap(),
        CtlCommand::Open {
            target: OsString::from("-weird.rs"),
            disposition: CtlOpenDisposition::Tab,
        }
    );
    assert_eq!(
        ctl(&["collect"]).unwrap(),
        CtlCommand::Collect { title: None }
    );
    assert_eq!(
        ctl(&["collect", "--title", "cargo check"]).unwrap(),
        CtlCommand::Collect {
            title: Some("cargo check".into()),
        }
    );
    assert_eq!(
        ctl(&["collect", "--title=rg"]).unwrap(),
        CtlCommand::Collect {
            title: Some("rg".into()),
        }
    );
    for bad in [
        &[][..],
        &["bogus"],
        &["status", "extra"],
        &["reload", "extra"],
        &["open"],
        &["open", "--bogus", "a.rs"],
        &["open", "a.rs", "b.rs"],
        &["collect", "--title"],
        &["collect", "--title="],
        &["collect", "extra"],
    ] {
        assert!(ctl(bad).is_err(), "{bad:?}");
    }
}
