//! Host-side SSH bridge launch (`strop --on-host ssh://[user@]host[:port]/path`, `#1101`).
//!
//! Runs `strop --ui-stdio` on the remote host over the system `ssh` client and paints its
//! `strop-bridge` Protocol 3 frames locally through [`crate::terminal::bridge_client`].
//! Handshake, missing-binary detection, platform verification (`Linux x86_64` only), install
//! confirmation, and SSH error reporting all complete before raw mode or the alternate screen
//! are entered.
use crate::terminal::bridge_client::{self, BridgeError};
use std::{
    error::Error,
    ffi::OsString,
    io::{self, BufRead, Read, Write},
    os::unix::ffi::OsStrExt,
    path::Path,
    process::{ExitStatus, Stdio},
    thread,
};
use strop_server::{config::ThemeId, location::RemoteTarget, HostCaps};

/// Bound captured SSH stderr so a noisy peer cannot exhaust local memory.
const STDERR_CAP: usize = 64 * 1024;

/// Supported host platform for `--on-host` remote installation (`#1104`).
const SUPPORTED_PLATFORM: &str = "Linux x86_64";

pub(crate) fn run(
    target: &RemoteTarget,
    readonly: bool,
    theme: Option<ThemeId>,
    caps: &HostCaps,
) -> Result<(), Box<dyn Error>> {
    match launch_once(target, readonly, theme, caps)? {
        LaunchOutcome::Done => Ok(()),
        LaunchOutcome::MissingStrop => offer_install_and_retry(target, readonly, theme, caps),
    }
}

enum LaunchOutcome {
    Done,
    MissingStrop,
}

fn launch_once(
    target: &RemoteTarget,
    readonly: bool,
    theme: Option<ThemeId>,
    caps: &HostCaps,
) -> Result<LaunchOutcome, Box<dyn Error>> {
    let mut cmd = caps
        .programs
        .command("ssh")
        .map_err(|err| format!("failed to run ssh: {err}"))?;
    cmd.args(ssh_base_args(target))
        .arg(remote_strop_command(target, readonly, theme))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|err| format!("failed to run ssh: {err}"))?;
    let child_stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("ssh stdin pipe unavailable"))?;
    let child_stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("ssh stdout pipe unavailable"))?;
    let child_stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("ssh stderr pipe unavailable"))?;

    let stderr_handle = thread::Builder::new()
        .name("strop-ssh-stderr".into())
        .spawn(move || drain_capped(child_stderr, STDERR_CAP))?;

    let bridge_result = bridge_client::run_stream_checked(child_stdout, child_stdin, caps);
    let status = child.wait();
    let stderr_bytes = stderr_handle.join().unwrap_or_default();
    let stderr_text = String::from_utf8_lossy(&stderr_bytes).trim().to_owned();

    match bridge_result {
        Ok(()) => Ok(LaunchOutcome::Done),
        Err(BridgeError::Mismatch(detail)) => Err(detail.into()),
        Err(BridgeError::ClosedBeforeHello) => {
            let status = status?;
            if is_missing_strop(status, &stderr_text) {
                return Ok(LaunchOutcome::MissingStrop);
            }
            if !stderr_text.is_empty() {
                return Err(stderr_text.into());
            }
            Err(format!("ssh exited before bridge handshake ({status})").into())
        }
        Err(BridgeError::Io(err)) => {
            if !stderr_text.is_empty() {
                return Err(format!("{err}\n{stderr_text}").into());
            }
            Err(err.into())
        }
    }
}

fn offer_install_and_retry(
    target: &RemoteTarget,
    readonly: bool,
    theme: Option<ThemeId>,
    caps: &HostCaps,
) -> Result<(), Box<dyn Error>> {
    let platform = probe_platform(target, caps)?;
    if platform != SUPPORTED_PLATFORM {
        return Err(format!(
            "host {} is {platform}; strop runs on x86_64 Linux only (use `strop ssh://...` without --on-host for SFTP mode)",
            target.host
        )
        .into());
    }

    let version = env!("CARGO_PKG_VERSION");
    let install_cmd = install_command(version);
    let mut err = io::stderr().lock();
    writeln!(err, "strop is not installed on {}.", target.host)?;
    writeln!(err, "Install command:\n  {install_cmd}")?;
    write!(err, "Install strop {version} on {}? [y/N] ", target.host)?;
    err.flush()?;
    drop(err);

    let mut answer = String::new();
    let _ = io::stdin().lock().read_line(&mut answer)?;
    if !answer.trim().eq_ignore_ascii_case("y") {
        return Ok(());
    }

    let output = caps
        .programs
        .command("ssh")?
        .args(ssh_base_args(target))
        .arg(&install_cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .map_err(|e| format!("failed to run ssh for install: {e}"))?;
    if !output.success() {
        return Err(format!("remote install on {} failed ({output})", target.host).into());
    }

    match launch_once(target, readonly, theme, caps)? {
        LaunchOutcome::Done => Ok(()),
        LaunchOutcome::MissingStrop => Err(format!(
            "strop was installed on {}, but `~/.local/bin/strop` could not be started",
            target.host
        )
        .into()),
    }
}

fn probe_platform(target: &RemoteTarget, caps: &HostCaps) -> Result<String, Box<dyn Error>> {
    let output = caps
        .programs
        .command("ssh")?
        .args(ssh_base_args(target))
        .arg("uname -sm")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to probe platform on {}: {e}", target.host))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if !stderr.is_empty() {
            return Err(stderr.into());
        }
        return Err(format!(
            "could not probe platform on {} ({})",
            target.host, output.status
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn install_command(version: &str) -> String {
    format!(
        "curl -fsSL https://strop.dev/install.sh | STROP_VERSION=v{version} STROP_INSTALL_DIR=\"$HOME/.local/bin\" STROP_INSTALL_YES=1 sh"
    )
}

fn is_missing_strop(status: ExitStatus, stderr: &str) -> bool {
    if status.code() == Some(127) {
        return true;
    }
    let lower = stderr.to_ascii_lowercase();
    lower.contains("strop: not found") || lower.contains("strop: command not found")
}

fn drain_capped(mut reader: impl Read, cap: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let left = cap.saturating_sub(out.len());
                if left > 0 {
                    out.extend_from_slice(&buf[..n.min(left)]);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    out
}

fn ssh_base_args(target: &RemoteTarget) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("-T"),
        OsString::from("-o"),
        OsString::from("BatchMode=yes"),
        OsString::from("-o"),
        OsString::from("ClearAllForwardings=yes"),
    ];
    if let Some(port) = target.port {
        args.push(OsString::from("-p"));
        args.push(OsString::from(port.to_string()));
    }
    let dest = match &target.user {
        Some(user) => format!("{user}@{}", target.host),
        None => target.host.clone(),
    };
    args.push(OsString::from(dest));
    args.push(OsString::from("--"));
    args
}

fn remote_strop_command(target: &RemoteTarget, readonly: bool, theme: Option<ThemeId>) -> OsString {
    let mut cmd = String::from("PATH=\"$HOME/.local/bin:$PATH\" exec strop --ui-stdio");
    if readonly {
        cmd.push_str(" -R");
    }
    if let Some(theme) = theme {
        cmd.push_str(" --theme ");
        cmd.push_str(&shell_quote(theme.name().as_bytes()));
    }
    if let Some(line) = target.line {
        cmd.push_str(&format!(" +{line}"));
    }
    cmd.push_str(" -- ");
    cmd.push_str(&remote_path_arg(&target.path, target.home_relative));
    OsString::from(cmd)
}

fn remote_path_arg(path: &Path, home_relative: bool) -> String {
    let bytes = path.as_os_str().as_bytes();
    if home_relative && bytes.first() == Some(&b'~') {
        if bytes.len() == 1 {
            return "~".to_owned();
        }
        if let Some(rest) = bytes.strip_prefix(b"~/") {
            return format!("~/{}", shell_quote(rest));
        }
        if let Some(slash) = bytes.iter().position(|&b| b == b'/') {
            let user = &bytes[1..slash];
            if !user.is_empty()
                && user
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            {
                let prefix = String::from_utf8_lossy(&bytes[..=slash]);
                return format!("{prefix}{}", shell_quote(&bytes[slash + 1..]));
            }
        }
    }
    shell_quote(bytes)
}

fn shell_quote(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len().saturating_add(2));
    out.push('\'');
    for ch in text.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample(path: &str, home_relative: bool) -> RemoteTarget {
        RemoteTarget {
            user: Some("alice".into()),
            host: "devbox".into(),
            port: Some(2222),
            path: PathBuf::from(path),
            home_relative,
            line: Some(42),
        }
    }

    #[test]
    fn ssh_args_pin_noninteractive_options_and_end_with_double_dash() {
        let args: Vec<String> = ssh_base_args(&sample("/srv/app", false))
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            vec![
                "-T",
                "-o",
                "BatchMode=yes",
                "-o",
                "ClearAllForwardings=yes",
                "-p",
                "2222",
                "alice@devbox",
                "--",
            ]
        );
    }

    #[test]
    fn remote_command_quotes_paths_and_preserves_home_tilde_expansion() {
        let abs = remote_strop_command(&sample("/tmp/it's here/a.rs", false), true, None);
        assert_eq!(
            abs.to_string_lossy(),
            "PATH=\"$HOME/.local/bin:$PATH\" exec strop --ui-stdio -R +42 -- '/tmp/it'\\''s here/a.rs'"
        );
        let home = remote_strop_command(&sample("~/my dir/lib.rs", true), false, None);
        assert_eq!(
            home.to_string_lossy(),
            "PATH=\"$HOME/.local/bin:$PATH\" exec strop --ui-stdio +42 -- ~/'my dir/lib.rs'"
        );
    }

    #[test]
    fn install_command_pins_client_version_into_local_bin() {
        let cmd = install_command("0.84.0");
        assert!(cmd.contains("https://strop.dev/install.sh"));
        assert!(cmd.contains("STROP_VERSION=v0.84.0"));
        assert!(cmd.contains("STROP_INSTALL_DIR=\"$HOME/.local/bin\""));
        assert!(cmd.contains("STROP_INSTALL_YES=1"));
    }
}
