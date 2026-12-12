use super::*;
use crate::Error;

fn launch() -> Launch {
    Launch {
        program: "/bin/sh".into(),
        arguments: vec!["-c".into(), "true".into()],
        directory: "/work".into(),
        environment: vec![("KEY".into(), "value".into())],
    }
}

fn refused(launch: &Launch) -> String {
    match launch.validate() {
        Err(Error::Protocol(detail)) => detail,
        Err(Error::Capacity(detail)) => format!("capacity: {detail}"),
        other => panic!("launch must be refused, got {other:?}"),
    }
}

#[test]
fn a_plain_launch_is_valid() {
    launch().validate().unwrap();
}

#[test]
fn an_empty_program_is_refused() {
    let mut launch = launch();
    launch.program = OsString::new();
    assert_eq!(refused(&launch), "invalid captured terminal launch");
}

#[test]
fn a_relative_directory_is_refused() {
    let mut launch = launch();
    launch.directory = "work".into();
    assert_eq!(refused(&launch), "invalid captured terminal launch");
}

#[test]
fn arguments_are_bounded_at_the_item_limit() {
    let mut launch = launch();
    launch.arguments = vec!["a".into(); MAX_LAUNCH_ITEMS];
    launch.validate().unwrap();
    launch.arguments.push("a".into());
    assert_eq!(refused(&launch), "invalid captured terminal launch");
}

#[test]
fn environment_is_bounded_at_the_item_limit() {
    let mut launch = launch();
    launch.environment = vec![("K".into(), "v".into()); MAX_LAUNCH_ITEMS];
    launch.validate().unwrap();
    launch.environment.push(("K".into(), "v".into()));
    assert_eq!(refused(&launch), "invalid captured terminal launch");
}

#[test]
fn a_nul_anywhere_is_refused() {
    for edit in [
        (|l: &mut Launch| l.program = "/bin/s\0h".into()) as fn(&mut Launch),
        |l| l.directory = "/wo\0rk".into(),
        |l| l.arguments.push("a\0b".into()),
        |l| l.environment.push(("K\0".into(), "v".into())),
        |l| l.environment.push(("K".into(), "v\0".into())),
    ] {
        let mut launch = launch();
        edit(&mut launch);
        assert_eq!(refused(&launch), "NUL in terminal launch context");
    }
}

#[test]
fn the_context_is_bounded_in_bytes() {
    let mut launch = launch();
    launch.arguments.clear();
    launch.environment.clear();
    // program + directory = 7 + 5 bytes; one argument fills the rest.
    let fixed = launch.program.len() + launch.directory.as_os_str().len();
    launch.arguments = vec!["a".repeat(MAX_LAUNCH_BYTES - fixed).into()];
    launch.validate().unwrap();
    launch.arguments = vec!["a".repeat(MAX_LAUNCH_BYTES - fixed + 1).into()];
    assert_eq!(refused(&launch), "capacity: terminal launch context");
}

#[test]
fn the_context_bytes_add_up_across_values() {
    let mut launch = launch();
    launch.environment.clear();
    let fixed = launch.program.len() + launch.directory.as_os_str().len();
    let half = (MAX_LAUNCH_BYTES - fixed) / 2;
    launch.arguments = vec!["a".repeat(half).into(), "b".repeat(half + 1).into()];
    assert_eq!(refused(&launch), "capacity: terminal launch context");
    launch.arguments = vec!["a".repeat(half).into(), "b".repeat(half).into()];
    launch.validate().unwrap();
}

#[test]
fn environment_keys_must_be_names() {
    for key in ["", "A=B", "=", "A="] {
        let mut launch = launch();
        launch.environment = vec![(key.into(), "v".into())];
        assert_eq!(
            refused(&launch),
            "invalid terminal environment key",
            "{key:?}"
        );
    }
    let mut launch = launch();
    launch.environment = vec![("A".into(), "x=y".into())];
    launch.validate().unwrap();
}

#[test]
fn the_remote_shell_launch_carries_only_the_terminal_identity() {
    let launch = Launch::shell_remote("/srv".into(), None);
    launch.validate().unwrap();
    assert_eq!(launch.program, OsString::from("/bin/sh"));
    assert_eq!(launch.arguments.len(), 3);
    assert_eq!(launch.directory, PathBuf::from("/srv"));
    let keys: Vec<_> = launch
        .environment
        .iter()
        .map(|(k, _)| k.to_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        ["TERM", "TERM_PROGRAM", "TERM_PROGRAM_VERSION", "COLORTERM"]
    );
    let with = Launch::shell_remote("/srv".into(), Some("ls".into()));
    assert_eq!(
        with.arguments[3..],
        [OsString::from("-c"), OsString::from("ls")]
    );
}
