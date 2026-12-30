//! `strop ctl open | collect | reload | status` CLI client (`#1179`).
use crate::cli::CtlCommand;
use std::{
    error::Error,
    ffi::OsStr,
    io::{self, Read},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use strop_server::{
    ctl::{self, CtlDir, CtlRequest},
    HostCaps, LocalFs,
};

const MAX_STDIN_BYTES: u64 = 8 * 1024 * 1024;

pub(crate) fn run(command: CtlCommand, caps: &HostCaps) -> Result<(), Box<dyn Error>> {
    let dir = CtlDir::for_current_user(caps.env.runtime_dir.as_deref(), caps.files)?;
    let cwd = std::env::current_dir()?;
    let socket = ctl::resolve_socket(caps.env.socket.as_deref(), &dir, &cwd)?;

    let request = match command {
        CtlCommand::Status => CtlRequest::Status,
        CtlCommand::Reload => CtlRequest::Reload,
        CtlCommand::Open {
            target,
            disposition,
        } => {
            let (raw_path, line, col) = parse_open_target(caps.files, &target)?;
            let abs = if raw_path.is_absolute() {
                raw_path
            } else {
                cwd.join(raw_path)
            };
            CtlRequest::Open {
                path: abs,
                line,
                col,
                disposition,
            }
        }
        CtlCommand::Collect { title } => {
            let mut body = String::new();
            io::stdin()
                .take(MAX_STDIN_BYTES)
                .read_to_string(&mut body)?;
            let hits = ctl::parse_collect_lines(&body, &cwd);
            if hits.is_empty() {
                return Err("nothing to collect — no file:line targets found on stdin".into());
            }
            CtlRequest::Collect {
                title: title.unwrap_or_else(|| "ctl collect".to_owned()),
                hits,
            }
        }
    };

    let response = ctl::send(caps.files, &socket, &request)?;
    if !response.ok {
        return Err(response.message.into());
    }
    if let Some(status) = response.status {
        if let Some(session) = status.session {
            println!("session: {session}");
        }
        println!("pid: {}", status.pid);
        println!("workspace: {}", status.cwd.display());
        println!("buffers: {} ({} modified)", status.buffers, status.modified);
        println!("active: {}", status.active);
    } else if !response.message.is_empty() {
        println!("{}", response.message);
    }
    Ok(())
}

/// Parse `path`, `path:line`, or `path:line:col` while preserving raw Unix path bytes.
fn parse_open_target(
    files: LocalFs,
    raw: &OsStr,
) -> Result<(PathBuf, Option<usize>, Option<usize>), String> {
    let bytes = raw.as_bytes();
    if bytes.is_empty() {
        return Err("ctl open requires a file path".into());
    }
    // If the literal path already exists on disk, treat colons as part of the filename.
    let literal = Path::new(raw);
    if files.exists(literal) {
        return Ok((literal.to_path_buf(), None, None));
    }
    let parse_pos = |slice: &[u8]| -> Option<usize> {
        let text = std::str::from_utf8(slice).ok()?;
        let n = text.parse::<usize>().ok()?;
        (n > 0).then_some(n)
    };
    if let Some(c2) = bytes.iter().rposition(|&b| b == b':') {
        if let Some(last) = parse_pos(&bytes[c2 + 1..]) {
            let head = &bytes[..c2];
            if let Some(c1) = head.iter().rposition(|&b| b == b':') {
                if let Some(line) = parse_pos(&head[c1 + 1..]) {
                    if c1 > 0 {
                        return Ok((
                            PathBuf::from(OsStr::from_bytes(&head[..c1])),
                            Some(line),
                            Some(last),
                        ));
                    }
                }
            }
            if c2 > 0 {
                return Ok((PathBuf::from(OsStr::from_bytes(head)), Some(last), None));
            }
        }
    }
    Ok((literal.to_path_buf(), None, None))
}

#[cfg(test)]
mod tests {
    use super::parse_open_target;
    use std::ffi::OsStr;
    use std::path::PathBuf;

    #[test]
    fn open_target_parses_path_line_and_col() {
        let files = strop_server::mint_host_caps().files;
        assert_eq!(
            parse_open_target(files, OsStr::new("src/lib.rs")),
            Ok((PathBuf::from("src/lib.rs"), None, None))
        );
        assert_eq!(
            parse_open_target(files, OsStr::new("src/lib.rs:42")),
            Ok((PathBuf::from("src/lib.rs"), Some(42), None))
        );
        assert_eq!(
            parse_open_target(files, OsStr::new("src/lib.rs:42:7")),
            Ok((PathBuf::from("src/lib.rs"), Some(42), Some(7)))
        );
    }
}
