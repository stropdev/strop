//! Finite Git execution in the owning namespace: local runs spawn `git`
//! here (libgit2 keeps the in-process hot paths), and SSH workspaces run
//! byte-exact `git` on the host as a channel on the endpoint's master
//! (plan 0090 §5). Both are the same bounded, cancellable capture. The
//! selection ([`GitExec`]) and what a run reports ([`GitRun`]) are the
//! model crate's; exit codes are data, and output bounds surface as
//! `dropped` counts there.

use crate::cap::Programs;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::process::{
    capture_with, stream_with, CaptureError, CapturePolicy, StdinPolicy, StreamError, StreamPolicy,
};
use strop_core::worker::CancelToken;

use strop_git::{GitExec, GitExecError, GitRun, ReadError};
use tauten::cap::MonotonicClock;

/// Retained output for one Git run. A parser requiring complete records
/// refuses a truncated head.
const OUTPUT_LIMIT: u64 = 16 * 1024 * 1024;
const STDERR_LIMIT: u64 = 64 * 1024;
pub(crate) const DEADLINE: Duration = Duration::from_secs(60);

/// Runs `git` where a [`GitExec`] says, local here or as a channel on the host, with the
/// clock its deadlines are measured on.
#[derive(Clone, Copy)]
pub struct Runner<'a> {
    pub exec: &'a GitExec<'a>,
    pub clock: MonotonicClock,
    pub programs: &'a Programs,
}

/// The program could not be started at all.
fn not_started(error: std::io::Error) -> GitExecError {
    GitExecError::Spawn(format!("spawn git: {error}"))
}

fn run_guarded(
    runner: &Runner<'_>,
    argv: &[OsString],
    deadline: Duration,
    cancel: &CancelToken,
) -> Result<GitRun, GitExecError> {
    let clock = runner.clock;
    match runner.exec {
        GitExec::Local { workdir } => capture(
            &mut local_git(runner.programs, workdir, argv).map_err(not_started)?,
            deadline,
            cancel,
            clock,
        ),
        GitExec::Remote { host, workdir } => {
            let mut words: Vec<&OsStr> = vec![OsStr::new("git")];
            words.extend(argv.iter().map(OsString::as_os_str));
            let mut command =
                crate::process::ssh_command(runner.programs, host, &words, Some(workdir))
                    .map_err(not_started)?;
            capture(&mut command, deadline, cancel, clock)
        }
    }
}

impl Runner<'_> {
    /// Run the read `git <argv>` in the selected repository, guarded
    /// against the repository's own config ([`guarded`]). No argument is
    /// executable shell text, even with control bytes: the remote line
    /// quotes every word.
    pub(crate) fn run(
        &self,
        argv: &[OsString],
        cancel: &CancelToken,
    ) -> Result<GitRun, GitExecError> {
        run_guarded(self, &guarded(argv, Hooks::Off), DEADLINE, cancel)
    }

    /// A commit or branch switch the user asked for, with the caller's
    /// deadline. It keeps the repository's hooks — a commit's pre-commit
    /// and commit-msg hooks are the user's own checks and may lint or
    /// test for minutes — and is otherwise guarded like a read.
    pub(crate) fn run_porcelain(
        &self,
        argv: &[OsString],
        deadline: Duration,
        cancel: &CancelToken,
    ) -> Result<GitRun, GitExecError> {
        run_guarded(self, &guarded(argv, Hooks::Run), deadline, cancel)
    }

    /// Run one bounded `git` invocation that must exit zero with a
    /// complete stdout record stream, returning those bytes. Nonzero
    /// exits and truncated output are typed errors carrying git's own
    /// stderr — the shared shape every memory query wants.
    pub(crate) fn run_records(
        &self,
        op: &'static str,
        argv: &[OsString],
        cancel: &CancelToken,
    ) -> Result<Vec<u8>, ReadError> {
        self.complete(op, argv, cancel).map(|run| run.stdout)
    }

    /// A run that exited zero with all of its stdout.
    fn complete(
        &self,
        op: &'static str,
        argv: &[OsString],
        cancel: &CancelToken,
    ) -> Result<GitRun, ReadError> {
        let run = self
            .run(argv, cancel)
            .map_err(|error| ReadError::Exec { op, error })?;
        if !run.success {
            return Err(ReadError::Refused {
                op,
                stderr: String::from_utf8_lossy(&run.stderr).into_owned(),
            });
        }
        if run.stdout_dropped > 0 {
            return Err(ReadError::Truncated {
                op,
                dropped: run.stdout_dropped,
            });
        }
        Ok(run)
    }

    /// A `git` run whose stdout reaches `consume` as it is printed — a
    /// long history walk shows its first rows while git is still walking
    /// (0101 §2.2). A remote run is captured and handed over whole. Nonzero
    /// exits are typed errors with git's stderr, as in
    /// [`Runner::run_records`]. Returns the stderr of a run that exited zero:
    /// a walk that lost an object can still do that (#1211).
    pub(crate) fn stream_records(
        &self,
        op: &'static str,
        argv: &[OsString],
        cancel: &CancelToken,
        mut consume: impl FnMut(&[u8]),
    ) -> Result<Vec<u8>, ReadError> {
        let GitExec::Local { workdir } = self.exec else {
            let run = self.complete(op, argv, cancel)?;
            consume(&run.stdout);
            return Ok(run.stderr);
        };
        let mut command =
            local_git(self.programs, workdir, &guarded(argv, Hooks::Off)).map_err(|error| {
                ReadError::Exec {
                    op,
                    error: not_started(error),
                }
            })?;
        // the caller looks for git's own `error:`, not its translation
        command.env("LC_ALL", "C");
        let policy = StreamPolicy {
            stderr_limit: STDERR_LIMIT,
            stderr_tail: 0,
            deadline: DEADLINE,
            hold_stdin: false,
        };
        let output = stream_with(&mut command, cancel, &policy, self.clock, |bytes| {
            consume(bytes);
            Ok::<(), std::convert::Infallible>(())
        })
        .map_err(|error| {
            let error = match error {
                StreamError::Spawn(message) => GitExecError::Spawn(format!("spawn git: {message}")),
                StreamError::Cancelled => GitExecError::Cancelled,
                StreamError::TimedOut(after) => GitExecError::TimedOut(after),
                StreamError::Failure(failure) => GitExecError::Failed(failure.message),
                StreamError::Consumer(never) => match never {},
            };
            ReadError::Exec { op, error }
        })?;
        if !output.status.success() {
            return Err(ReadError::Refused {
                op,
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        Ok(output.stderr)
    }
}

/// Whether a git command runs the repository's hooks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hooks {
    /// A commit or switch the user asked for: their hooks are theirs.
    Run,
    /// Everything else.
    Off,
}

/// Config a repository can carry that makes git run a program while
/// strop only reads it (plan 0108 H9): a project unpacked from an
/// archive brings its own `.git/config`. Every git strop starts
/// overrides these on the command line, before the subcommand.
const GUARDS: &[&str] = &[
    "--no-pager",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "log.showSignature=false",
];

/// Subcommands that produce diffs: textconv drivers and external diff
/// programs are refused after the subcommand (they have no global
/// override).
const DIFF_GUARDS: &[(&str, &[&str])] = &[
    ("blame", &["--no-textconv"]),
    ("diff", &["--no-textconv", "--no-ext-diff"]),
    ("log", &["--no-textconv", "--no-ext-diff"]),
    ("show", &["--no-textconv", "--no-ext-diff"]),
];

/// `argv` with the guards every git command strop starts carries.
fn guarded(argv: &[OsString], hooks: Hooks) -> Vec<OsString> {
    let mut words: Vec<OsString> = GUARDS.iter().map(OsString::from).collect();
    if hooks == Hooks::Off {
        words.extend(["-c", "core.hooksPath=/dev/null"].map(OsString::from));
    }
    let mut rest = argv.iter();
    // `-c key=value` pairs the caller put first stay before the subcommand
    while let Some(word) = rest.next() {
        let option = word == "-c";
        words.push(word.clone());
        if option {
            words.extend(rest.next().cloned());
            continue;
        }
        if let Some((_, flags)) = DIFF_GUARDS.iter().find(|(name, _)| word == *name) {
            words.extend(flags.iter().map(OsString::from));
        }
        break;
    }
    words.extend(rest.cloned());
    words
}

/// A local `git` in `workdir`; optional locks are off, so a read never
/// rewrites the index behind the user's own git.
fn local_git(programs: &Programs, workdir: &Path, argv: &[OsString]) -> std::io::Result<Command> {
    let mut command = programs.command("git")?;
    command
        .arg("-C")
        .arg(workdir)
        .args(argv)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_PAGER", "cat");
    Ok(command)
}

fn capture(
    command: &mut Command,
    deadline: Duration,
    cancel: &CancelToken,
    clock: MonotonicClock,
) -> Result<GitRun, GitExecError> {
    let policy = CapturePolicy {
        stdout_limit: OUTPUT_LIMIT,
        stderr_limit: STDERR_LIMIT,
        stderr_tail: 0,
        deadline,
        stdin: StdinPolicy::Null,
    };
    let output = capture_with(command, cancel, &policy, clock).map_err(|error| match error {
        CaptureError::Spawn(message) => GitExecError::Spawn(format!("spawn git: {message}")),
        CaptureError::Cancelled => GitExecError::Cancelled,
        CaptureError::TimedOut(after) => GitExecError::TimedOut(after),
        CaptureError::Failure(failure) => GitExecError::Failed(failure.message),
    })?;
    Ok(GitRun {
        success: output.status.success(),
        code: output.status.code(),
        stdout: output.stdout,
        stderr: output.stderr,
        stdout_dropped: output.stdout_dropped,
        stderr_dropped: output.stderr_dropped,
    })
}

/// `exec` run on this process's clock.
#[cfg(test)]
pub(crate) fn runner<'a>(caps: &'a crate::cap::HostCaps, exec: &'a GitExec<'a>) -> Runner<'a> {
    Runner {
        exec,
        clock: caps.clock,
        programs: &caps.programs,
    }
}

/// Test seam: hand one closure a real worker-issued cancellation
/// token (CancelToken cannot be constructed outside strop-core's
/// worker machinery) and return its value.
#[cfg(test)]
pub(crate) fn with_token<T>(work: impl FnOnce(CancelToken) -> T) -> T {
    let (tokens, receiver) = std::sync::mpsc::channel();
    let (release, waiting) = std::sync::mpsc::channel::<()>();
    let owner = crate::worker::spawn(
        "git-exec-test",
        |_| {},
        move |token| {
            tokens.send(token).expect("test receives token");
            let _ = waiting.recv();
            strop_core::worker::Outcome::Success(())
        },
    );
    let token = receiver.recv().expect("worker issued token");
    let result = work(token);
    drop(release);
    drop(owner);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_path_arguments_select_the_exact_index_entry() {
        use std::os::unix::ffi::OsStrExt;
        let directory = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init(directory.path()).unwrap();
        let name = std::ffi::OsStr::from_bytes(b"- odd \xff.txt");
        let path = std::path::Path::new(name);
        std::fs::write(directory.path().join(path), "content\n").unwrap();
        let mut index = repo.index().unwrap();
        index.add_path(path).unwrap();
        index.write().unwrap();
        let exec = GitExec::Local {
            workdir: directory.path(),
        };
        let argv = ["ls-files".into(), "-z".into(), "--".into(), name.into()];
        let run =
            with_token(|token| runner(&crate::cap::mint_host_caps(), &exec).run(&argv, &token))
                .expect("git runs");
        assert!(run.success);
        assert_eq!(run.stdout, b"- odd \xff.txt\0");
    }

    /// Nonzero exits are data, not errors: the run succeeds as a run,
    /// and the caller reads the code.
    #[test]
    fn local_exit_codes_are_data() {
        let directory = tempfile::tempdir().unwrap();
        let _repo = git2::Repository::init(directory.path()).unwrap();
        let exec = GitExec::Local {
            workdir: directory.path(),
        };
        let argv: Vec<OsString> = vec![
            "rev-parse".into(),
            "--verify".into(),
            "--quiet".into(),
            "no-such-ref".into(),
        ];
        let run =
            with_token(|token| runner(&crate::cap::mint_host_caps(), &exec).run(&argv, &token))
                .expect("git runs");
        assert!(!run.success);
        assert_eq!(run.code, Some(1));
    }

    /// run_records refuses a nonzero exit with git's own stderr — an
    /// honest message, never a silent empty record set.
    #[test]
    fn run_records_reports_nonzero_exits() {
        let directory = tempfile::tempdir().unwrap();
        let _repo = git2::Repository::init(directory.path()).unwrap();
        let exec = GitExec::Local {
            workdir: directory.path(),
        };
        let argv: Vec<OsString> = vec!["log".into(), "--format=".into(), "no-such-sha".into()];
        assert!(
            with_token(|token| runner(&crate::cap::mint_host_caps(), &exec)
                .run_records("git log", &argv, &token))
            .is_err(),
            "an invalid revision must not become an empty successful record set"
        );
    }
}

#[cfg(test)]
mod display_tests {
    use super::*;

    #[test]
    fn exec_errors_read_as_sentences() {
        assert_eq!(GitExecError::Spawn("no git".into()).to_string(), "no git");
        assert_eq!(GitExecError::Failed("broke".into()).to_string(), "broke");
        assert_eq!(GitExecError::Cancelled.to_string(), "git was cancelled");
        assert_eq!(
            GitExecError::TimedOut(Duration::from_secs(60)).to_string(),
            "git timed out after 60 s"
        );
    }
}
