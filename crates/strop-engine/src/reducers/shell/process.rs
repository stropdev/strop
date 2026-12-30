//! Shell commands: `sh -c` run through [`ProcessPort`], the one process runner. This file
//! only builds the pure request and reads the bytes back as text.

use super::jobs::ProcessOutput;
use strop_core::process::{ProcessPort, ProcessSpec, RunOutput};
use strop_core::worker::{CancelToken, Failure, FailureKind, Outcome};

/// Most bytes kept of either stream before the run fails.
const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;

pub(crate) fn run_shell(
    port: &dyn ProcessPort,
    command: &str,
    cwd: &std::path::Path,
    ctl_socket: Option<&std::path::Path>,
    input: Option<String>,
    token: &CancelToken,
) -> Outcome<ProcessOutput> {
    let mut env = Vec::new();
    if let Some(socket) = ctl_socket {
        env.push(("STROP_SOCKET".into(), socket.as_os_str().to_owned()));
    }
    let spec = ProcessSpec {
        program: "sh".into(),
        args: vec!["-c".into(), command.into()],
        cwd: Some(cwd.to_path_buf()),
        env,
        input: input.map(String::into_bytes),
        timeout: None,
    };
    match port.run_bounded(spec, OUTPUT_LIMIT, token) {
        Outcome::Success(output) => {
            let (output, valid) = text(output);
            if valid {
                Outcome::Success(output)
            } else {
                Outcome::Failed {
                    failure: not_utf8(),
                    partial: Some(output),
                }
            }
        }
        Outcome::Failed { failure, partial } => Outcome::Failed {
            failure,
            partial: partial.map(|output| text(output).0),
        },
        Outcome::Cancelled(reason) => Outcome::Cancelled(reason),
    }
}

fn not_utf8() -> Failure {
    Failure::new(FailureKind::Io, "shell output is not UTF-8")
}

/// The streams as text, and whether both were valid UTF-8 (invalid bytes become U+FFFD).
fn text(output: RunOutput) -> (ProcessOutput, bool) {
    let mut valid = true;
    let mut decode = |bytes: Vec<u8>| match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            valid = false;
            String::from_utf8_lossy(error.as_bytes()).into_owned()
        }
    };
    let stdout = decode(output.stdout);
    let stderr = decode(output.stderr);
    (ProcessOutput { stdout, stderr }, valid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_that_is_not_utf8_fails_with_the_lossy_text_kept() {
        let outcome = run_shell(
            strop_host::process::port(&strop_host::cap::mint_host_caps()).as_ref(),
            "printf 'a\\377b'",
            std::path::Path::new("."),
            None,
            None,
            &CancelToken::fresh(),
        );
        match outcome {
            Outcome::Failed {
                failure,
                partial: Some(output),
            } => {
                assert_eq!(failure.kind, FailureKind::Io);
                assert_eq!(output.stdout, "a\u{fffd}b");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_shell_runs_its_command_in_the_given_directory_with_input() {
        let directory = tempfile::tempdir().unwrap();
        let outcome = run_shell(
            strop_host::process::port(&strop_host::cap::mint_host_caps()).as_ref(),
            "cat; pwd",
            directory.path(),
            None,
            Some("in\n".into()),
            &CancelToken::fresh(),
        );
        match outcome {
            Outcome::Success(output) => {
                let canonical = std::fs::canonicalize(directory.path()).unwrap();
                assert_eq!(output.stdout, format!("in\n{}\n", canonical.display()));
            }
            other => panic!("{other:?}"),
        }
    }
}
