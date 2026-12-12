use super::*;
use crate::exec::GitRun;

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn run(code: Option<i32>, stdout: &str, stderr: &str) -> GitRun {
    GitRun {
        success: code == Some(0),
        code,
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
        stdout_dropped: 0,
        stderr_dropped: 0,
    }
}

fn exit_of(error: RemoteGitError) -> (&'static str, i32, String) {
    match error {
        RemoteGitError::Exit { op, code, stderr } => (op, code, stderr),
        other => panic!("expected an exit error, got {other:?}"),
    }
}

#[test]
fn a_zero_exit_returns_its_stdout() {
    assert_eq!(
        exit_or_bytes("op", &run(Some(0), "bytes", "")).unwrap(),
        b"bytes"
    );
}

#[test]
fn a_nonzero_exit_names_the_operation_code_and_trimmed_stderr() {
    let error = exit_or_bytes("op", &run(Some(3), "", "boom\n\n")).unwrap_err();
    assert_eq!(exit_of(error), ("op", 3, "boom".into()));
    let error = exit_or_bytes("op", &run(None, "", "killed\n")).unwrap_err();
    assert_eq!(exit_of(error), ("op", -1, "killed".into()));
}

#[test]
fn truncated_output_is_refused_before_the_exit_code_is_read() {
    let mut truncated = run(Some(0), "head", "");
    truncated.stdout_dropped = 9;
    assert_eq!(
        exit_or_bytes("op", &truncated).unwrap_err(),
        RemoteGitError::Truncated {
            op: "op",
            dropped: 9
        }
    );
}

#[test]
fn discovery_reads_the_toplevel_or_the_honest_absence() {
    assert_eq!(
        discover_from_run(&run(Some(0), "/srv/repo\n", "")).unwrap(),
        Some(PathBuf::from("/srv/repo"))
    );
    assert!(discover_from_run(&run(Some(0), "relative\n", "")).is_err());
    assert_eq!(
        discover_from_run(&run(
            Some(128),
            "",
            "fatal: not a git repository (or any parent)"
        ))
        .unwrap(),
        None
    );
    // Another fatal is an error, not an absence.
    let error = discover_from_run(&run(Some(128), "", "fatal: bad object\n")).unwrap_err();
    assert_eq!(
        exit_of(error),
        ("rev-parse --show-toplevel", 128, "fatal: bad object".into())
    );
    // The right text under another code is an error too.
    assert!(discover_from_run(&run(Some(1), "", "not a git repository")).is_err());
    let error = discover_from_run(&run(None, "", "")).unwrap_err();
    assert_eq!(exit_of(error).1, -1);
}

#[test]
fn head_sha_distinguishes_unborn_from_failure() {
    assert_eq!(
        head_sha_from_run(&run(Some(0), &format!("{SHA}\n"), "")).unwrap(),
        Some(SHA.to_string())
    );
    assert!(head_sha_from_run(&run(Some(0), "nonsense\n", "")).is_err());
    assert_eq!(head_sha_from_run(&run(Some(1), "", "")).unwrap(), None);
    let error = head_sha_from_run(&run(Some(128), "", "fatal\n")).unwrap_err();
    assert_eq!(exit_of(error), ("rev-parse HEAD", 128, "fatal".into()));
    let error = head_sha_from_run(&run(None, "", "")).unwrap_err();
    assert_eq!(exit_of(error).1, -1);
}

#[test]
fn head_branch_distinguishes_detached_from_failure() {
    assert_eq!(
        head_branch_from_run(&run(Some(0), "main\n", "")).unwrap(),
        Some("main".to_string())
    );
    assert_eq!(head_branch_from_run(&run(Some(0), "\n", "")).unwrap(), None);
    assert_eq!(head_branch_from_run(&run(Some(128), "", "")).unwrap(), None);
    let error = head_branch_from_run(&run(Some(2), "", "x\n")).unwrap_err();
    assert_eq!(exit_of(error), ("symbolic-ref HEAD", 2, "x".into()));
    let error = head_branch_from_run(&run(None, "", "")).unwrap_err();
    assert_eq!(exit_of(error).1, -1);
}

#[test]
fn errors_read_as_sentences() {
    assert_eq!(RemoteGitError::Exec("no ssh".into()).to_string(), "no ssh");
    assert_eq!(
        RemoteGitError::Capability("other host".into()).to_string(),
        "other host"
    );
    assert_eq!(
        RemoteGitError::Exit {
            op: "log",
            code: 2,
            stderr: " bad \n".into()
        }
        .to_string(),
        "log: git exited 2: bad"
    );
    assert_eq!(
        RemoteGitError::Parse("log").to_string(),
        "log: unparseable git output"
    );
    assert_eq!(
        RemoteGitError::Utf8("blob").to_string(),
        "blob is not UTF-8"
    );
    assert_eq!(
        RemoteGitError::Truncated {
            op: "log",
            dropped: 7
        }
        .to_string(),
        "log: output truncated (7 bytes dropped)"
    );
}

#[test]
fn shas_are_forty_to_sixty_four_hex_characters() {
    use super::parsers::parse_sha;
    assert_eq!(parse_sha(SHA.as_bytes(), "w").unwrap(), SHA);
    assert_eq!(parse_sha(format!(" {SHA}\n").as_bytes(), "w").unwrap(), SHA);
    let long = "a".repeat(64);
    assert_eq!(parse_sha(long.as_bytes(), "w").unwrap(), long);
    assert!(parse_sha("a".repeat(39).as_bytes(), "w").is_err());
    assert!(parse_sha("a".repeat(65).as_bytes(), "w").is_err());
    assert!(parse_sha(b"", "w").is_err());
    assert!(parse_sha("g".repeat(40).as_bytes(), "w").is_err());
}
