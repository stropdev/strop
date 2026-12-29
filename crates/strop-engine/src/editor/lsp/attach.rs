//! Asynchronous attach discovery (R6): config layers, workspace root,
//! trust and the executability check run on a worker thread — never on
//! the dispatch path. Completion is a pure serializable `AttachRecord`
//! (R11); the live transport is handed over through a side table keyed
//! by server identity, so replay injects records without spawning or
//! faking a client. Remote discovery (0036 RW8) lives in
//! [`super::remote`]; this module owns the shared record/key types and
//! the local path.
pub(super) mod member;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use strop_core::worker::{CancelToken, WorkerId};
use strop_core::workspace::Filesystem;
use strop_lsp::languages::LayerDiagnostic;
use strop_lsp::port::{Events, LspClient, LspHostPort};
use strop_lsp::registry::{self, ServerSpec};
use strop_lsp::ServerId;

/// A live connection produced by discovery: the client handle plus the
/// gate its events wait behind until the editor adopts it.
pub(crate) struct LiveTransport {
    pub client: Arc<dyn LspClient>,
    pub events: Arc<super::events::ServerEvents>,
}

/// What discovery was asked to do — the tape records this before any
/// native config/trust/executability work runs. `target` distinguishes
/// the local workspace from a remote endpoint: the same language on
/// two filesystems is two different attempts.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AttachArgs {
    pub ticket: WorkerId,
    #[serde(with = "strop_core::path_serde")]
    pub path: PathBuf,
    pub language: String,
    pub target: Filesystem,
}

/// The serializable outcome of one attach attempt. Refusals carry
/// `server: None`; a spawned (or replayed) server keeps its identity.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AttachRecord {
    pub ticket: WorkerId,
    pub server: Option<ServerId>,
    pub language: String,
    pub name: String,
    #[serde(with = "strop_core::path_serde")]
    pub root: PathBuf,
    #[serde(default)]
    pub target: Filesystem,
    pub outcome: AttachDecision,
    /// Malformed layer diagnostics met while loading the config layers
    /// for this attempt (0033 §2) — reported even when a valid
    /// fallback server attached.
    #[serde(default)]
    pub layers: Vec<LayerDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AttachDecision {
    Attached,
    /// The local worker observed this actual marker-backed project.
    Discovered,
    /// The worker revalidated this already live placement; no new transport.
    Reused(ServerId),
    NoServer,
    Cancelled,
    TrustRequired {
        command: String,
    },
    TrustError {
        error: String,
    },
    NotExecutable {
        #[serde(default)]
        command: String,
        #[serde(default)]
        reason: String,
        hint: String,
    },
    SpawnFailed {
        #[serde(default)]
        reason: String,
    },
    /// Remote discovery infrastructure failed (owned connection lost,
    /// remote probe unreachable). Non-sticky: the next attach attempt
    /// re-discovers rather than caching a transient failure.
    RemoteIo {
        #[serde(default)]
        reason: String,
    },
}

impl AttachDecision {
    /// Stable trace label for attach completions.
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Attached | Self::Discovered => "attached",
            Self::Reused(_) => "reused",
            Self::NoServer => "no_server",
            Self::Cancelled => "cancelled",
            Self::TrustRequired { .. } => "trust_required",
            Self::TrustError { .. } => "trust_error",
            Self::NotExecutable { .. } => "not_executable",
            Self::SpawnFailed { .. } => "spawn_failed",
            Self::RemoteIo { .. } => "remote_io",
        }
    }
}

/// One attach attempt's identity: filesystem target + language. A
/// remote workspace and a local one sharing a language never share a
/// pending attempt, refusal or placement (0036 RW8).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct AttachKey {
    pub target: Filesystem,
    pub language: String,
    pub path: PathBuf,
}

/// One live/replayed server placement: a language inside a root on one
/// filesystem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attachment {
    pub language: String,
    pub root: PathBuf,
    pub server: ServerId,
    pub target: Filesystem,
}

pub(crate) struct AttachState {
    /// Services start explicitly (the startup action), never as a
    /// constructor side effect — live and replayed runs perform the
    /// same transition. Default false: pure test editors never spawn.
    pub enabled: bool,
    /// Attach discovery in flight: key → owning ticket. Later attempts
    /// replace the ticket, so stale completions are refused and the
    /// superseded worker is cancelled.
    pub pending: HashMap<AttachKey, WorkerId>,
    /// Terminal refusals per key. Trust and remote-io refusals
    /// re-check on every attach attempt (`:trust` must work;
    /// connections recover); the rest are reported once.
    pub refused: HashMap<AttachKey, AttachDecision>,
    pub trust_roots: HashMap<AttachKey, PathBuf>,
    /// Malformed layer diagnostics ever reported by discovery, deduped
    /// — a healthy Ready must not erase them (0033 §2).
    pub layer_diagnostics: Vec<LayerDiagnostic>,
    /// Servers placed for (target, language, root) — live or replayed.
    pub attached: Vec<Attachment>,
    pub(super) members: member::Placements,
    /// Unopened projects waiting for bounded warm-up (0063 §2):
    /// absolute root + language hint. Drained while the workspace-symbols
    /// picker is open; replaced, never accumulated, on a newer observation.
    pub warm_queue: std::collections::VecDeque<strop_picker::WarmProject>,
    /// Warm-up attempts in flight (0063 §2): their completions record
    /// per-project status rows; document attach completions never do.
    /// Cleared with the warm queue when the surface changes.
    pub warm_attempts: std::collections::HashSet<AttachKey>,
    /// Live transports published by discovery workers, keyed by server.
    pub transport: Arc<Mutex<HashMap<ServerId, LiveTransport>>>,
    /// Servers spawned but not yet ready: server -> the `lsp.initialize`
    /// ticket held until the server reports ready, fails or is retired.
    pub initializing: HashMap<ServerId, WorkerId>,
    tx: AttachTx,
}

/// The attach records' way onto the scheduler's channel.
#[derive(Clone)]
pub(crate) struct AttachTx(crate::effect::EngineSender<crate::editor::events::EngineEvent>);

impl strop_core::shutdown::ShutdownSender<AttachRecord> for AttachTx {
    fn deliver(&self, record: AttachRecord) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(
            &self.0,
            crate::editor::events::EngineEvent::LspAttach(Box::new(record)),
        )
    }
}

impl AttachState {
    pub(crate) fn new(
        events: crate::effect::EngineSender<crate::editor::events::EngineEvent>,
    ) -> Self {
        Self {
            enabled: false,
            pending: HashMap::new(),
            refused: HashMap::new(),
            trust_roots: HashMap::new(),
            layer_diagnostics: Vec::new(),
            attached: Vec::new(),
            members: member::Placements::default(),
            warm_queue: std::collections::VecDeque::new(),
            transport: Arc::new(Mutex::new(HashMap::new())),
            warm_attempts: std::collections::HashSet::new(),
            initializing: HashMap::new(),
            tx: AttachTx(events),
        }
    }

    /// A sender for one more discovery worker.
    pub(crate) fn attach_channel(&self) -> AttachTx {
        self.tx.clone()
    }
}

/// Where discovery runs: the local workspace, or one remote endpoint
/// whose canonical trigger file is `file` and whose owned connection is
/// reachable through `client`.
pub(crate) enum DiscoverPlace {
    Local {
        directory: PathBuf,
        cwd: PathBuf,
        git_workdir: Option<PathBuf>,
        member: Option<member::Request>,
    },
    Remote {
        file: strop_core::workspace::RemoteFile,
        client: strop_core::remote::RemoteClient,
    },
}

/// Everything the discovery worker owns for one attempt.
pub(crate) struct DiscoverInput {
    pub ticket: WorkerId,
    pub place: DiscoverPlace,
    pub ext: String,
    pub language: &'static str,
    pub state_dir: Option<PathBuf>,
    /// The resolved XDG layer path (`languages::xdg_path()`), injected
    /// so tests never read a real HOME. Trusted local user
    /// configuration — the only local layer a remote attach reads.
    pub xdg: Option<PathBuf>,
    /// `PATH`, from the editor's host environment.
    pub path: Option<std::ffi::OsString>,
    pub transport: Arc<Mutex<HashMap<ServerId, LiveTransport>>>,
    /// Finds the repository a remote attach roots in.
    pub git: Arc<dyn strop_git::port::Git>,
    /// Local filesystem port for reading the trust store (#500).
    pub local: crate::editor::namespace::LocalFs,
    /// Host LSP port for config loading, executability probes, and spawning (#500).
    pub host: Arc<dyn LspHostPort>,
}

/// Native discovery, dispatched by target: local layers → spec →
/// workspace root → trust → executability → spawn, or the remote
/// equivalent in [`super::remote`]. Runs entirely on the discovery
/// worker; the only editor contact is the completion record (and, on
/// success, the side-table transport). `None` means the attempt was
/// cancelled — nothing is reported.
pub(crate) fn discover(input: DiscoverInput, token: &CancelToken) -> Option<AttachRecord> {
    match &input.place {
        DiscoverPlace::Local {
            directory,
            cwd,
            git_workdir,
            member,
        } => Some(discover_local(
            &input,
            directory,
            cwd,
            git_workdir.as_deref(),
            member.as_ref(),
            token,
        )),
        DiscoverPlace::Remote { file, client } => {
            super::remote::discover(&input, file, client, token)
        }
    }
}

/// Local discovery: config layers → spec → workspace root → trust →
/// executability → spawn.
fn discover_local(
    input: &DiscoverInput,
    directory: &Path,
    cwd: &Path,
    git_workdir: Option<&Path>,
    member: Option<&member::Request>,
    token: &CancelToken,
) -> AttachRecord {
    let DiscoverInput {
        ticket,
        ext,
        language,
        state_dir,
        xdg,
        path,
        transport,
        local,
        host,
        ..
    } = input;
    let resolved = match member {
        Some(request) => {
            match request.resolve(&**host, cwd, directory, language, xdg.as_deref(), token) {
                Ok(resolved) => resolved,
                Err(error) => {
                    return AttachRecord {
                        ticket: *ticket,
                        server: None,
                        language: language.to_string(),
                        name: language.to_string(),
                        root: directory.to_owned(),
                        target: Filesystem::Local,
                        outcome: AttachDecision::SpawnFailed {
                            reason: error.to_string(),
                        },
                        layers: Vec::new(),
                    };
                }
            }
        }
        None => None,
    };
    let (languages, root, pin) = if let Some(resolved) = resolved {
        (resolved.languages, resolved.root, Some(resolved.pin))
    } else {
        let languages = host.load_local_languages(xdg.as_deref(), directory);
        let root = languages.project_root.clone().unwrap_or_else(|| {
            git_workdir
                .filter(|workdir| directory.starts_with(workdir))
                .map_or_else(|| host.workspace_root(directory, cwd), Path::to_owned)
        });
        (languages, root, None)
    };
    // Malformed layers ride along with every outcome (0033 §2) — even
    // a healthy fallback attach must keep diagnosing them.
    let layers: Vec<LayerDiagnostic> = languages.layer_diagnostics().to_vec();
    let refused = |outcome: AttachDecision, name: String, root: PathBuf| AttachRecord {
        ticket: *ticket,
        server: None,
        language: language.to_string(),
        name,
        root,
        target: Filesystem::Local,
        outcome,
        layers: layers.clone(),
    };
    let Some(spec) = registry::for_extension(ext, &languages) else {
        return refused(AttachDecision::NoServer, language.to_string(), root);
    };
    let name = spec.name.to_string();
    // The actual selected configuration root owns the command, never the
    // spelling of an enclosing project or a sibling with that name.
    if let Some(outcome) = trust_refusal(local.as_port(), &spec, state_dir.as_deref(), &root) {
        return refused(outcome, name, root);
    }
    // The executability check is pure metadata (0033 §3): no process is
    // spawned, so no orphan probe exists and an untrusted project
    // command is never executed merely to test it.
    let probe = pin.as_deref().map(|pin| pin.probe_root());
    match host.command_status(&spec, probe.as_deref().unwrap_or(&root), path.as_deref()) {
        registry::CommandStatus::Executable => {}
        registry::CommandStatus::Unrunnable(reason) => {
            let decision = AttachDecision::NotExecutable {
                command: spec.command.to_string(),
                reason: reason.to_string(),
                hint: install_hint(&spec),
            };
            return refused(decision, name, root);
        }
    }
    let discovered = pin.is_some() && member.is_some();
    if token.is_cancelled() {
        return refused(AttachDecision::Cancelled, name, root);
    }
    let events = super::events::ServerEvents::held();
    let spawned = match (pin, member) {
        (Some(pin), Some(request)) => {
            let check = request.launch_check(cwd, pin.project(), language);
            if let Some(server) = request.reusable(&*pin, &spec) {
                if let Err(error) = check() {
                    return refused(
                        AttachDecision::SpawnFailed {
                            reason: error.to_string(),
                        },
                        name,
                        root,
                    );
                }
                return refused(AttachDecision::Reused(server), name, root);
            }
            pin.spawn(
                &spec,
                strop_lsp::Workspace::Local { root: root.clone() },
                Events::shared(events.clone()),
                check,
            )
        }
        _ => host.spawn_local(
            &spec,
            strop_lsp::Workspace::Local { root: root.clone() },
            Events::shared(events.clone()),
            &root,
        ),
    };
    match spawned {
        Ok(client) => {
            let server = client.id();
            if let Ok(mut table) = transport.lock() {
                table.insert(server, LiveTransport { client, events });
            }
            AttachRecord {
                ticket: *ticket,
                server: Some(server),
                language: language.to_string(),
                name,
                root,
                target: Filesystem::Local,
                outcome: if discovered {
                    AttachDecision::Discovered
                } else {
                    AttachDecision::Attached
                },
                layers,
            }
        }
        Err(reason) => refused(AttachDecision::SpawnFailed { reason }, name, root),
    }
}

fn trust_refusal(
    fs: &dyn strop_core::fs::LocalFsPort,
    spec: &ServerSpec<'_>,
    state_dir: Option<&std::path::Path>,
    root: &std::path::Path,
) -> Option<AttachDecision> {
    if !spec.project_executable {
        return None;
    }
    match crate::session::is_trusted(fs, state_dir, root) {
        Ok(true) => None,
        Ok(false) => Some(AttachDecision::TrustRequired {
            command: spec.command.to_string(),
        }),
        Err(error) => Some(AttachDecision::TrustError {
            error: error.to_string(),
        }),
    }
}

pub(super) fn install_hint(spec: &ServerSpec<'_>) -> String {
    match spec.install_hint {
        Some(hint) => hint.to_string(),
        None => format!(
            "install `{}` or fix the command in languages.toml",
            spec.command
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(place: DiscoverPlace, ext: &str) -> DiscoverInput {
        DiscoverInput {
            ticket: WorkerId::new(0),
            place,
            ext: ext.into(),
            language: "nosuchlanguage",
            state_dir: None,
            xdg: None,
            path: None,
            transport: Arc::new(Mutex::new(HashMap::new())),
            git: Arc::new(strop_git::port::Unavailable),
            local: crate::editor::namespace::LocalFs::default(),
            host: strop_host::lsp::host_port(),
        }
    }

    #[test]
    fn attach_keys_separate_local_from_remote_targets() {
        let endpoint =
            strop_core::workspace::RemoteEndpoint::parse("ssh://builder.example").unwrap();
        let local = AttachKey {
            target: Filesystem::Local,
            language: "rust".into(),
            path: "/workspace/a.rs".into(),
        };
        let remote = AttachKey {
            target: Filesystem::Remote(endpoint),
            language: "rust".into(),
            path: "/workspace/a.rs".into(),
        };
        assert_ne!(local, remote);
        // Pending and refusal maps keyed this way never conflate a
        // local attach with a remote one for the same language.
        let mut pending = HashMap::new();
        pending.insert(local, WorkerId::new(1));
        assert!(!pending.contains_key(&remote));
    }

    #[test]
    fn decision_labels_are_stable() {
        assert_eq!(
            AttachDecision::RemoteIo { reason: "x".into() }.label(),
            "remote_io"
        );
        assert_eq!(AttachDecision::Attached.label(), "attached");
    }

    #[test]
    fn local_discovery_refuses_without_a_server() {
        // An extension no layer or registry entry covers: an honest
        // NoServer refusal, target local, no layer diagnostics.
        let dir = std::path::Path::new("/w/definitely-not-here");
        let record = std::thread::scope(|scope| {
            let (tokens, issued) = std::sync::mpsc::channel();
            let _handle = strop_host::worker::spawn_scoped(
                scope,
                "attach-test-token",
                |_| {},
                move |token| {
                    strop_core::shutdown::send_or_shutdown(&tokens, token);
                    strop_core::worker::Outcome::Success(())
                },
            );
            let token = issued.recv().expect("worker issued token");
            discover_local(
                &input(
                    DiscoverPlace::Local {
                        directory: dir.to_owned(),
                        cwd: dir.to_path_buf(),
                        git_workdir: None,
                        member: None,
                    },
                    ".nosuchlang",
                ),
                dir,
                dir,
                None,
                None,
                &token,
            )
        });
        assert_eq!(record.outcome, AttachDecision::NoServer);
        assert_eq!(record.target, Filesystem::Local);
        assert_eq!(record.root, dir);
        assert!(record.layers.is_empty());
    }
}
