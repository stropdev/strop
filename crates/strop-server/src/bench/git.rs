//! Running `git` to build a benchmark repository.

use std::io::{self, Write};
use std::process::Stdio;

pub(super) fn git(
    bench: &super::Bench,
    dir: &std::path::Path,
    args: &[&str],
    stdin: Option<&[u8]>,
) -> io::Result<()> {
    let mut child = bench
        .caps
        .programs
        .command("git")?
        .args(["-c", "gc.auto=0", "-c", "maintenance.auto=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .spawn()?;
    if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
        pipe.write_all(bytes)?;
    }
    if child.wait()?.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("git {args:?} failed")))
    }
}
