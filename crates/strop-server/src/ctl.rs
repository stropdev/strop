//! Authenticated UNIX control socket (`$XDG_RUNTIME_DIR/strop/ctl/<id>.sock`, `#1179`).
//!
//! Both interactive terminal runs (`strop FILE`) and session servers (`strop session serve NAME`)
//! bind a `0600` control socket inside a `0700` user-owned directory, export `STROP_SOCKET` to
//! `:!cmd` children, and drain incoming `strop ctl` commands on the main editor loop thread
//! without touching the tape-persisted `Request` schema.
use crate::Session;
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread::{self, JoinHandle, Thread},
    time::Duration,
};
pub use strop_engine::editor::{CtlOpenDisposition, CtlStatus};
use strop_host::cap::LocalFs;

/// Maximum incoming control request line (8 MiB, matching shell capture limit).
const MAX_REQUEST_BYTES: u64 = 8 * 1024 * 1024;
/// Maximum response line size.
const MAX_RESPONSE_BYTES: u64 = 64 * 1024;
/// Read timeout per control client connection.
const IO_TIMEOUT: Duration = Duration::from_secs(10);

/// Private `0700` directory holding `strop ctl` sockets (`$XDG_RUNTIME_DIR/strop/ctl` or
/// `/tmp/strop-$UID/ctl`).
#[derive(Clone, Debug)]
pub struct CtlDir {
    path: PathBuf,
    files: LocalFs,
}

fn denied(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

fn check_private(files: LocalFs, path: &Path, uid: u32) -> io::Result<()> {
    let meta = files.symlink_metadata(path)?;
    if !meta.is_dir() {
        return Err(denied(format!("{} is not a directory", path.display())));
    }
    if meta.uid() != uid {
        return Err(denied(format!(
            "{} is owned by another user (uid {})",
            path.display(),
            meta.uid()
        )));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(denied(format!(
            "{} is accessible to others (mode {:o}); expected 0700",
            path.display(),
            meta.mode() & 0o777
        )));
    }
    Ok(())
}

impl CtlDir {
    /// Default control socket directory for the current user.
    pub fn for_current_user(runtime_dir: Option<&Path>, files: LocalFs) -> io::Result<Self> {
        let uid = files.metadata("/proc/self")?.uid();
        match runtime_dir.filter(|dir| dir.is_absolute()) {
            Some(dir) => Self::create(files, &dir.join("strop/ctl"), &[dir.join("strop")], uid),
            None => {
                let base = PathBuf::from(format!("/tmp/strop-{uid}"));
                Self::create(files, &base.join("ctl"), std::slice::from_ref(&base), uid)
            }
        }
    }

    /// Control socket directory at an explicit path (created `0700`).
    pub fn at(path: &Path, files: LocalFs) -> io::Result<Self> {
        let uid = files.metadata("/proc/self")?.uid();
        Self::create(files, path, &[], uid)
    }

    fn create(files: LocalFs, path: &Path, parents: &[PathBuf], uid: u32) -> io::Result<Self> {
        files.create_dir_with(fs::DirBuilder::new().recursive(true).mode(0o700), path)?;
        for parent in parents {
            check_private(files, parent, uid)?;
        }
        check_private(files, path, uid)?;
        Ok(Self {
            path: path.to_path_buf(),
            files,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn socket(&self, name: &str) -> io::Result<PathBuf> {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        if name.is_empty() || name.len() > 64 || name.starts_with('.') || !name.chars().all(plain) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid control socket name {name:?}"),
            ));
        }
        Ok(self.path.join(format!("{name}.sock")))
    }

    pub fn sockets(&self) -> io::Result<Vec<PathBuf>> {
        let mut out = Vec::new();
        for entry in self.files.read_dir(&self.path)? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) == Some("sock") {
                out.push(path);
            }
        }
        out.sort();
        Ok(out)
    }
}

/// One `file:line[:col]` target collected from compiler/grep output (`strop ctl collect`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectHit {
    pub path: PathBuf,
    pub line: usize,
    pub col: Option<usize>,
}

/// Wire request on the `strop ctl` UNIX domain socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CtlRequest {
    Status,
    Reload,
    Open {
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
        disposition: CtlOpenDisposition,
    },
    Collect {
        title: String,
        hits: Vec<CollectHit>,
    },
}

/// Wire status payload returned by `strop ctl status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusReport {
    pub pid: u32,
    pub session: Option<String>,
    pub cwd: PathBuf,
    pub buffers: usize,
    pub modified: usize,
    pub active: String,
}

/// Wire response on the `strop ctl` UNIX domain socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CtlResponse {
    pub ok: bool,
    pub message: String,
    pub status: Option<StatusReport>,
}

fn encode_disposition(d: CtlOpenDisposition) -> &'static str {
    match d {
        CtlOpenDisposition::Current => "current",
        CtlOpenDisposition::Split => "split",
        CtlOpenDisposition::VSplit => "vsplit",
        CtlOpenDisposition::Tab => "tab",
    }
}

fn decode_disposition(s: &str) -> Result<CtlOpenDisposition, String> {
    match s {
        "current" => Ok(CtlOpenDisposition::Current),
        "split" => Ok(CtlOpenDisposition::Split),
        "vsplit" => Ok(CtlOpenDisposition::VSplit),
        "tab" => Ok(CtlOpenDisposition::Tab),
        other => Err(format!("unknown disposition {other:?}")),
    }
}

fn encode_request(req: &CtlRequest) -> Value {
    match req {
        CtlRequest::Status => json!({"cmd": "status"}),
        CtlRequest::Reload => json!({"cmd": "reload"}),
        CtlRequest::Open {
            path,
            line,
            col,
            disposition,
        } => json!({
            "cmd": "open",
            "path": path.to_string_lossy(),
            "line": line,
            "col": col,
            "disposition": encode_disposition(*disposition),
        }),
        CtlRequest::Collect { title, hits } => json!({
            "cmd": "collect",
            "title": title,
            "hits": hits.iter().map(|h| json!({
                "path": h.path.to_string_lossy(),
                "line": h.line,
                "col": h.col,
            })).collect::<Vec<_>>(),
        }),
    }
}

fn req_usize(obj: &serde_json::Map<String, Value>, key: &str) -> Result<usize, String> {
    let n = obj
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("missing integer field {key:?}"))?;
    usize::try_from(n).map_err(|_| format!("field {key:?} out of range"))
}

fn opt_usize(obj: &serde_json::Map<String, Value>, key: &str) -> Result<Option<usize>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let n = v
                .as_u64()
                .ok_or_else(|| format!("field {key:?} must be integer"))?;
            usize::try_from(n)
                .map(Some)
                .map_err(|_| format!("field {key:?} out of range"))
        }
    }
}

fn req_str<'a>(obj: &'a serde_json::Map<String, Value>, key: &str) -> Result<&'a str, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string field {key:?}"))
}

fn decode_request(raw: &str) -> Result<CtlRequest, String> {
    let value: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = value.as_object().ok_or("request must be a JSON object")?;
    match req_str(obj, "cmd")? {
        "status" => Ok(CtlRequest::Status),
        "reload" => Ok(CtlRequest::Reload),
        "open" => Ok(CtlRequest::Open {
            path: PathBuf::from(req_str(obj, "path")?),
            line: opt_usize(obj, "line")?,
            col: opt_usize(obj, "col")?,
            disposition: decode_disposition(req_str(obj, "disposition")?)?,
        }),
        "collect" => {
            let title = req_str(obj, "title")?.to_owned();
            let items = obj
                .get("hits")
                .and_then(Value::as_array)
                .ok_or("missing array field \"hits\"")?;
            let mut hits = Vec::with_capacity(items.len());
            for item in items {
                let item_obj = item.as_object().ok_or("hit must be a JSON object")?;
                hits.push(CollectHit {
                    path: PathBuf::from(req_str(item_obj, "path")?),
                    line: req_usize(item_obj, "line")?,
                    col: opt_usize(item_obj, "col")?,
                });
            }
            Ok(CtlRequest::Collect { title, hits })
        }
        other => Err(format!("unknown cmd {other:?}")),
    }
}

fn encode_response(resp: &CtlResponse) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("ok".into(), json!(resp.ok));
    map.insert("message".into(), json!(resp.message));
    if let Some(st) = &resp.status {
        map.insert(
            "status".into(),
            json!({
                "pid": st.pid,
                "session": st.session,
                "cwd": st.cwd.to_string_lossy(),
                "buffers": st.buffers,
                "modified": st.modified,
                "active": st.active,
            }),
        );
    }
    Value::Object(map)
}

fn decode_response(raw: &str) -> Result<CtlResponse, String> {
    let value: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = value.as_object().ok_or("response must be a JSON object")?;
    let ok = obj
        .get("ok")
        .and_then(Value::as_bool)
        .ok_or("missing bool field \"ok\"")?;
    let message = req_str(obj, "message")?.to_owned();
    let status = match obj.get("status") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let s = v.as_object().ok_or("status must be a JSON object")?;
            let pid = s
                .get("pid")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("missing u32 field \"pid\"")?;
            let session = match s.get("session") {
                None | Some(Value::Null) => None,
                Some(v) => Some(
                    v.as_str()
                        .ok_or("field \"session\" must be string")?
                        .to_owned(),
                ),
            };
            Some(StatusReport {
                pid,
                session,
                cwd: PathBuf::from(req_str(s, "cwd")?),
                buffers: req_usize(s, "buffers")?,
                modified: req_usize(s, "modified")?,
                active: req_str(s, "active")?.to_owned(),
            })
        }
    };
    Ok(CtlResponse {
        ok,
        message,
        status,
    })
}

struct Pending {
    request: CtlRequest,
    reply: mpsc::Sender<CtlResponse>,
}

/// Owned `strop ctl` listener bound for the lifetime of an interactive TUI or `session serve`.
pub struct CtlServer {
    files: LocalFs,
    socket: PathBuf,
    session_name: Option<String>,
    rx: mpsc::Receiver<Pending>,
    stopping: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl CtlServer {
    /// Bind `<dir>/<name>.sock` with mode `0600` (removing any stale dead socket first) and
    /// start the acceptor thread waking the calling loop thread on incoming requests.
    pub fn bind(dir: &CtlDir, name: &str, session_name: Option<String>) -> io::Result<Self> {
        let socket = dir.socket(name)?;
        if dir.files.exists(&socket) {
            match dir.files.connect_socket(&socket) {
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!("control socket {} is already live", socket.display()),
                    ));
                }
                Err(err) if is_dead(&err) => {
                    let _ = dir.files.remove_file(&socket);
                }
                Err(err) => return Err(err),
            }
        }
        let listener = dir.files.bind_socket(&socket)?;
        dir.files
            .set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
        let (tx, rx) = mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let owner = thread::current();
        let thread_stopping = Arc::clone(&stopping);
        let accept_thread = thread::Builder::new()
            .name("strop-ctl-accept".into())
            .spawn(move || accept_loop(listener, tx, owner, thread_stopping))?;
        Ok(Self {
            files: dir.files,
            socket,
            session_name,
            rx,
            stopping,
            accept_thread: Some(accept_thread),
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket
    }

    /// Execute any queued control requests against `session` on the editor loop thread.
    /// Returns `true` if at least one request was processed.
    pub fn drain(&self, session: &mut Session) -> bool {
        let mut handled = false;
        while let Ok(pending) = self.rx.try_recv() {
            handled = true;
            let response = apply_request(session, self.session_name.as_deref(), pending.request);
            let _ = pending.reply.send(response);
        }
        handled
    }
}

impl Drop for CtlServer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        let _ = self.files.connect_socket(&self.socket);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
        let _ = self.files.remove_file(&self.socket);
    }
}

fn accept_loop(
    listener: UnixListener,
    tx: mpsc::Sender<Pending>,
    owner: Thread,
    stopping: Arc<AtomicBool>,
) {
    for stream in listener.incoming() {
        if stopping.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else { continue };
        let _ = handle_client(stream, &tx, &owner);
    }
}

fn handle_client(
    mut stream: UnixStream,
    tx: &mpsc::Sender<Pending>,
    owner: &Thread,
) -> io::Result<()> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut line = String::new();
    let mut limited = BufReader::new(stream.try_clone()?.take(MAX_REQUEST_BYTES));
    limited.read_line(&mut line)?;
    let response = match decode_request(line.trim()) {
        Ok(request) => {
            let (reply_tx, reply_rx) = mpsc::channel();
            if tx
                .send(Pending {
                    request,
                    reply: reply_tx,
                })
                .is_err()
            {
                CtlResponse {
                    ok: false,
                    message: "editor is shutting down".into(),
                    status: None,
                }
            } else {
                owner.unpark();
                reply_rx
                    .recv_timeout(IO_TIMEOUT)
                    .unwrap_or_else(|_| CtlResponse {
                        ok: false,
                        message: "editor did not answer in time".into(),
                        status: None,
                    })
            }
        }
        Err(err) => CtlResponse {
            ok: false,
            message: format!("invalid control request: {err}"),
            status: None,
        },
    };
    let encoded = encode_response(&response).to_string();
    writeln!(stream, "{encoded}")?;
    stream.flush()
}

fn apply_request(
    session: &mut Session,
    session_name: Option<&str>,
    request: CtlRequest,
) -> CtlResponse {
    match request {
        CtlRequest::Status => {
            let st = session.editor().ctl_status();
            CtlResponse {
                ok: true,
                message: "ok".into(),
                status: Some(StatusReport {
                    pid: std::process::id(),
                    session: session_name.map(str::to_owned),
                    cwd: st.cwd,
                    buffers: st.buffers,
                    modified: st.modified,
                    active: st.active,
                }),
            }
        }
        CtlRequest::Reload => {
            let checked = session.editor_mut().ctl_reload();
            CtlResponse {
                ok: true,
                message: format!(
                    "checked {} buffer{}",
                    checked,
                    if checked == 1 { "" } else { "s" }
                ),
                status: None,
            }
        }
        CtlRequest::Open {
            path,
            line,
            col,
            disposition,
        } => match session.editor_mut().ctl_open(&path, line, col, disposition) {
            Ok(()) => CtlResponse {
                ok: true,
                message: format!("opening {}", path.display()),
                status: None,
            },
            Err(reason) => CtlResponse {
                ok: false,
                message: reason,
                status: None,
            },
        },
        CtlRequest::Collect { title, hits } => {
            let raw = hits.into_iter().map(|h| (h.path, h.line, h.col)).collect();
            match session.editor_mut().ctl_collect(title, raw) {
                Ok(count) => CtlResponse {
                    ok: true,
                    message: format!(
                        "collected {} hit{}",
                        count,
                        if count == 1 { "" } else { "s" }
                    ),
                    status: None,
                },
                Err(reason) => CtlResponse {
                    ok: false,
                    message: reason,
                    status: None,
                },
            }
        }
    }
}

fn is_dead(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
    )
}

/// Send one `CtlRequest` to `socket` and read its response.
pub fn send(files: LocalFs, socket: &Path, request: &CtlRequest) -> io::Result<CtlResponse> {
    let mut stream = files.connect_socket(socket)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let encoded = encode_request(request).to_string();
    writeln!(stream, "{encoded}")?;
    stream.flush()?;
    let mut line = String::new();
    BufReader::new(stream.take(MAX_RESPONSE_BYTES)).read_line(&mut line)?;
    if line.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "control socket closed without a response",
        ));
    }
    decode_response(line.trim()).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

/// Resolve the target control socket: explicit `$STROP_SOCKET` when set, otherwise auto-discover
/// the live instance in `dir` whose workspace root best covers `cwd` (removing stale sockets).
pub fn resolve_socket(explicit: Option<&Path>, dir: &CtlDir, cwd: &Path) -> io::Result<PathBuf> {
    if let Some(path) = explicit.filter(|p| !p.as_os_str().is_empty()) {
        return Ok(path.to_path_buf());
    }
    let caller_cwd = dir
        .files
        .canonicalize(cwd)
        .unwrap_or_else(|_| cwd.to_path_buf());
    let mut live: Vec<(PathBuf, PathBuf)> = Vec::new();
    for sock in dir.sockets()? {
        match send(dir.files, &sock, &CtlRequest::Status) {
            Ok(resp) if resp.ok => {
                if let Some(st) = resp.status {
                    let root = dir.files.canonicalize(&st.cwd).unwrap_or(st.cwd);
                    live.push((sock, root));
                }
            }
            Err(err) if is_dead(&err) => {
                let _ = dir.files.remove_file(&sock);
            }
            _ => {}
        }
    }
    if live.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no running strop instance found (start strop or set STROP_SOCKET)",
        ));
    }
    // Prefer the deepest workspace root that is an ancestor of (or equal to) the caller's cwd.
    let mut best: Option<(usize, PathBuf)> = None;
    for (sock, root) in &live {
        if caller_cwd.starts_with(root) {
            let depth = root.components().count();
            if best.as_ref().is_none_or(|(d, _)| depth > *d) {
                best = Some((depth, sock.clone()));
            }
        }
    }
    if let Some((_, sock)) = best {
        return Ok(sock);
    }
    if live.len() == 1 {
        return Ok(live[0].0.clone());
    }
    let roots: Vec<String> = live
        .iter()
        .map(|(s, r)| format!("{} ({})", r.display(), s.display()))
        .collect();
    Err(io::Error::new(
        io::ErrorKind::AddrNotAvailable,
        format!(
            "multiple strop instances running; set STROP_SOCKET or run from inside a workspace: {}",
            roots.join(", ")
        ),
    ))
}

/// Strip ANSI CSI/OSC escape sequences and parse `file:line[:col]` hits from compiler/grep output.
pub fn parse_collect_lines(text: &str, base_dir: &Path) -> Vec<CollectHit> {
    let mut hits = Vec::new();
    let mut last: Option<(PathBuf, usize, Option<usize>)> = None;
    for raw_line in text.lines() {
        let clean = strip_ansi(raw_line);
        let Some(span) = strop_engine::view::rows::shell::link_spans(&clean)
            .into_iter()
            .next()
        else {
            continue;
        };
        let path = PathBuf::from(&span.target.path);
        let abs = if path.is_absolute() {
            path
        } else {
            base_dir.join(path)
        };
        let key = (abs.clone(), span.target.line, span.target.col);
        if last.as_ref() == Some(&key) {
            continue;
        }
        last = Some(key);
        hits.push(CollectHit {
            path: abs,
            line: span.target.line,
            col: span.target.col,
        });
    }
    hits
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            skip_escape(&mut chars);
        } else {
            out.push(c);
        }
    }
    out
}

/// Skip a control sequence (`ESC [`, to its final byte) or an operating system command
/// (`ESC ]`, to BEL or `ESC \`). Any other escape is dropped alone.
fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    if chars.next_if_eq(&'[').is_some() {
        chars.by_ref().find(|c| ('@'..='~').contains(c));
    } else if chars.next_if_eq(&']').is_some() {
        while let Some(c) = chars.next() {
            if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_request_and_response_roundtrip() {
        let requests = [
            CtlRequest::Status,
            CtlRequest::Reload,
            CtlRequest::Open {
                path: PathBuf::from("/tmp/a.rs"),
                line: Some(12),
                col: Some(3),
                disposition: CtlOpenDisposition::VSplit,
            },
            CtlRequest::Collect {
                title: "cargo check".into(),
                hits: vec![CollectHit {
                    path: PathBuf::from("/tmp/b.rs"),
                    line: 4,
                    col: None,
                }],
            },
        ];
        for req in requests {
            let wire = encode_request(&req).to_string();
            assert_eq!(decode_request(&wire).unwrap(), req);
        }
        let resp = CtlResponse {
            ok: true,
            message: "ok".into(),
            status: Some(StatusReport {
                pid: 42,
                session: Some("work".into()),
                cwd: PathBuf::from("/repo"),
                buffers: 3,
                modified: 1,
                active: "src/lib.rs".into(),
            }),
        };
        let wire = encode_response(&resp).to_string();
        assert_eq!(decode_response(&wire).unwrap(), resp);
    }

    #[test]
    fn parse_collect_handles_cargo_rustc_grep_and_ansi_color() {
        let base = Path::new("/repo");
        let input = "\
\x1b[1;31merror[E0308]\x1b[0m: mismatched types
  --> \x1b[1msrc/lib.rs:42:5\x1b[0m
src/main.rs:10:12: unused variable
/abs/path/mod.rs:7: warning
plain non-location line
";
        let hits = parse_collect_lines(input, base);
        assert_eq!(
            hits,
            vec![
                CollectHit {
                    path: PathBuf::from("/repo/src/lib.rs"),
                    line: 42,
                    col: Some(5),
                },
                CollectHit {
                    path: PathBuf::from("/repo/src/main.rs"),
                    line: 10,
                    col: Some(12),
                },
                CollectHit {
                    path: PathBuf::from("/abs/path/mod.rs"),
                    line: 7,
                    col: None,
                },
            ]
        );
    }
}
