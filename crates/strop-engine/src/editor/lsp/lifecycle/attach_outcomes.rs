//! Attach completion handling: outcome publication, refusal and sticky
//! bookkeeping, per-project warm status rows, and the status-line
//! message for every decision — silence is not a report.
use super::super::super::picker::ProjectStatus;
use super::super::attach::member::Job;
use super::super::attach::AttachRecord;
use super::super::*;
use super::{layer_suffix, AttachKey};
use std::path::PathBuf;

impl Editor {
    /// A spawned server is initializing until it says ready, fails or is
    /// retired. That wait is a ticket of its own, so the table alone says
    /// the session is not idle.
    pub(in crate::editor) fn lsp_begin_initialize(&mut self, server: ServerId) {
        let id = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued.id,
            Err(error) => {
                self.world.message = error.message;
                return;
            }
        };
        self.lsp_state.attach.initializing.insert(server, id);
        let job = crate::effect::EngineJob::new("lsp.initialize", &(), |_| {}).key_only();
        self.launch_engine_job(id, job);
    }

    /// Shutdown does not wait for a server's handshake: every initialize
    /// ticket ends cancelled.
    pub(in crate::editor) fn lsp_stop_initializing(&mut self) {
        let mut tickets: Vec<_> = self.lsp_state.attach.initializing.drain().collect();
        tickets.sort_by_key(|(_, id)| id.get());
        for (_, id) in tickets {
            self.end_engine_ticket(
                id,
                &strop_core::worker::Outcome::<()>::Cancelled(
                    strop_core::worker::CancelReason::Shutdown,
                ),
            );
        }
    }

    /// The server's initialization is over: ready, failed or retired.
    pub(in crate::editor) fn lsp_initialized(
        &mut self,
        server: ServerId,
        outcome: &strop_core::worker::Outcome<()>,
    ) {
        if let Some(id) = self.lsp_state.attach.initializing.remove(&server) {
            self.end_engine_ticket(id, outcome);
        }
    }

    /// A discovery worker's one record ends its table ticket first (and
    /// drops its handle), then the outcome is published. A record whose
    /// ticket is not open is dropped unread.
    pub(crate) fn handle_lsp_attach(&mut self, record: AttachRecord) {
        let outcome: strop_core::worker::Outcome<()> =
            if matches!(record.outcome, attach::AttachDecision::Cancelled) {
                strop_core::worker::Outcome::Cancelled(
                    strop_core::worker::CancelReason::OwnerClosed,
                )
            } else {
                strop_core::worker::Outcome::Success(())
            };
        if !self.end_engine_ticket(record.ticket, &outcome) {
            return;
        }
        trace_attach(&*self.scheduler.trace_sink, &record);
        let member = self
            .lsp_state
            .attach
            .members
            .jobs
            .remove(&record.ticket)
            .filter(|_| {
                matches!(
                    record.outcome,
                    attach::AttachDecision::Discovered | attach::AttachDecision::Reused(_)
                )
            });
        let key = self
            .lsp_state
            .attach
            .pending
            .iter()
            .find_map(|(key, &owner)| (owner == record.ticket).then(|| key.clone()));
        let Some(key) = key else {
            trace::services::rejected(
                &*self.scheduler.trace_sink,
                "lsp",
                "attach completion superseded",
            );
            self.retire_superseded_transport(record.server);
            return;
        };
        self.lsp_state.attach.pending.remove(&key);
        // Warm-up completions feed per-project status rows (0063 §2);
        // document attach completions already have the status line.
        let warm = self.lsp_state.attach.warm_attempts.remove(&key);
        if differs_from_request(&key, &record, member.is_some()) {
            self.retire_superseded_transport(record.server);
            trace::services::rejected(
                &*self.scheduler.trace_sink,
                "lsp",
                "attach result differs from its requested workspace",
            );
            return;
        }
        let attach::AttachRecord {
            ticket: _,
            server,
            language,
            name,
            root,
            target,
            outcome,
            layers,
        } = record;
        // Malformed layers are diagnosed whatever the outcome (0033
        // §2): a healthy fallback server must not erase them.
        self.record_layer_diagnostics(&layers);
        let arrival = Arrival {
            key,
            warm,
            member,
            language,
            name,
            root,
            target,
            warning: layer_suffix(&layers),
        };
        let slot = match outcome {
            attach::AttachDecision::Cancelled => Slot::Freed,
            attach::AttachDecision::Reused(server) => reuse_server(self, &arrival, server),
            attach::AttachDecision::Attached | attach::AttachDecision::Discovered => match server {
                Some(server) => place_server(self, arrival, server),
                None => Slot::Kept,
            },
            decision => publish_refusal(self, arrival, decision),
        };
        // A completion freed a warm-up slot: keep the bounded queue
        // moving (0063 §2).
        if matches!(slot, Slot::Freed) {
            self.lsp_warm_progress();
        }
    }

    /// Record newly reported malformed-layer diagnostics (0033 §2),
    /// deduped: every later attach for the same layers is already
    /// covered.
    fn record_layer_diagnostics(&mut self, layers: &[strop_lsp::languages::LayerDiagnostic]) {
        for diagnostic in layers {
            let state = &mut self.lsp_state.attach;
            if !state.layer_diagnostics.contains(diagnostic) {
                state.layer_diagnostics.push(diagnostic.clone());
            }
        }
    }

    fn retire_superseded_transport(&mut self, server: Option<ServerId>) {
        let Some(server) = server else { return };
        let transport = self
            .lsp_state
            .attach
            .transport
            .lock()
            .ok()
            .and_then(|mut table| table.remove(&server));
        if let Some(attach::LiveTransport { client, events }) = transport {
            events.abandon();
            self.lsp_retire_client(server, client);
        }
    }
}

/// One admitted attach completion and the request it answers.
struct Arrival {
    key: AttachKey,
    warm: bool,
    member: Option<Job>,
    language: String,
    name: String,
    root: PathBuf,
    target: Filesystem,
    warning: Option<String>,
}

/// Whether the completion lets the warm-up queue advance.
enum Slot {
    Freed,
    Kept,
}

fn differs_from_request(key: &AttachKey, record: &attach::AttachRecord, member: bool) -> bool {
    let places = matches!(
        record.outcome,
        attach::AttachDecision::Attached
            | attach::AttachDecision::Discovered
            | attach::AttachDecision::Reused(_)
    );
    key.target != record.target
        || key.language != record.language
        || (member && places && !key.path.starts_with(&record.root))
}

fn record_healthy(editor: &mut Editor, arrival: &Arrival) {
    editor.record_project_status(
        arrival.key.path.clone(),
        ProjectStatus::healthy(&arrival.language),
    );
}

/// The worker found a live server for a member file.
fn reuse_server(editor: &mut Editor, arrival: &Arrival, server: ServerId) -> Slot {
    let Some(job) = &arrival.member else {
        return Slot::Freed;
    };
    let attach = &editor.lsp_state.attach;
    let still_placed = attach.attached.iter().any(|a| {
        a.server == server
            && a.target == arrival.target
            && a.language == arrival.language
            && a.root == arrival.root
    });
    if still_placed && attach.members.servers.contains_key(&server) {
        editor.lsp_accept_member_file(job, &arrival.key, server);
        if arrival.warm {
            record_healthy(editor, arrival);
        }
    }
    Slot::Freed
}

/// The server already placed at this root that may serve this arrival.
fn existing_placement(editor: &Editor, arrival: &Arrival) -> Option<ServerId> {
    let attach = &editor.lsp_state.attach;
    attach
        .attached
        .iter()
        .find(|attachment| {
            attachment.language == arrival.language
                && attachment.root == arrival.root
                && attachment.target == arrival.target
                // An ordinary ancestor config may already serve other
                // documents. Never adopt its unverified process (or replace
                // their binding); the certified cold placement is usable
                // only for its explicitly observed files.
                && (arrival.warm
                    || arrival.member.is_some()
                        == attach.members.servers.contains_key(&attachment.server))
        })
        .map(|a| a.server)
}

/// A second discovery of a placed root retires its spawned replacement.
fn adopt_existing(
    editor: &mut Editor,
    arrival: &Arrival,
    spawned: ServerId,
    existing: ServerId,
) -> Slot {
    editor.retire_superseded_transport(Some(spawned));
    if let Some(job) = &arrival.member {
        // Concurrent warm/cold discoveries can finish in either order. A
        // different launch configuration is not reuse.
        if editor
            .lsp_state
            .attach
            .members
            .servers
            .get(&existing)
            .is_none_or(|w| w.get() != job.witness.get())
        {
            if arrival.warm {
                let conflict = attach::AttachDecision::SpawnFailed {
                    reason: "another placement owns this root".into(),
                };
                editor.record_project_status(
                    arrival.key.path.clone(),
                    ProjectStatus::from_decision(&conflict, &arrival.language),
                );
            }
            return Slot::Freed;
        }
        editor.lsp_accept_member_file(job, &arrival.key, existing);
    }
    if arrival.warm {
        record_healthy(editor, arrival);
    }
    editor.lsp_did_open_document(editor.current());
    editor.lsp_reopen_restarted(&arrival.language, &arrival.root, &arrival.target);
    Slot::Freed
}

/// Publish a newly spawned server, or fold it into the existing placement.
fn place_server(editor: &mut Editor, arrival: Arrival, server: ServerId) -> Slot {
    editor.lsp_state.attach.refused.remove(&arrival.key);
    // Discovery only spawned a replacement. Keep the old failure visible
    // and explainable until this server Ready.
    if let Some(existing) = existing_placement(editor, &arrival) {
        return adopt_existing(editor, &arrival, server, existing);
    }
    if arrival.warm {
        record_healthy(editor, &arrival);
    }
    // The placement exists before any didOpen resolves against it — live
    // and replayed alike.
    editor.lsp_state.attach.attached.push(attach::Attachment {
        language: arrival.language.clone(),
        root: arrival.root.clone(),
        server,
        target: arrival.target.clone(),
    });
    editor.world.message = match &arrival.warning {
        Some(warning) => format!("lsp: {warning}"),
        None => format!("lsp: {} starting", arrival.name),
    };
    register_server(editor, &arrival, server);
    editor.lsp_begin_initialize(server);
    if let Some(job) = &arrival.member {
        editor
            .lsp_state
            .attach
            .members
            .servers
            .insert(server, job.witness.clone());
        editor.lsp_accept_member_file(job, &arrival.key, server);
    }
    editor.lsp_did_open_document(editor.current());
    editor.lsp_reopen_restarted(&arrival.language, &arrival.root, &arrival.target);
    Slot::Freed
}

/// Own the server record. A replayed server has identity only: its replies
/// arrive through the injected event stream.
fn register_server(editor: &mut Editor, arrival: &Arrival, server: ServerId) {
    let transport = editor
        .lsp_state
        .attach
        .transport
        .lock()
        .ok()
        .and_then(|mut table| table.remove(&server));
    let (client, events) = match transport {
        Some(attach::LiveTransport { client, events }) => (Some(client), Some(events)),
        None => (None, None),
    };
    editor.lsp_state.servers.push(LspServer {
        id: server,
        name: arrival.name.clone(),
        language: arrival.language.clone(),
        root: arrival.root.clone(),
        target: arrival.target.clone(),
        client,
        ready: false,
    });
    // The server is known: what it said while the editor did not know it
    // follows, in order.
    if let Some(events) = events {
        events.release(editor.scheduler.engine_sender());
    }
}

/// Remember why no server attached and say so, once for a sticky refusal.
fn publish_refusal(
    editor: &mut Editor,
    arrival: Arrival,
    decision: attach::AttachDecision,
) -> Slot {
    if arrival.warm {
        editor.record_project_status(
            arrival.key.path.clone(),
            ProjectStatus::from_decision(&decision, &arrival.language),
        );
    }
    let trust = matches!(
        decision,
        attach::AttachDecision::TrustRequired { .. } | attach::AttachDecision::TrustError { .. }
    );
    if trust {
        editor
            .lsp_state
            .attach
            .trust_roots
            .insert(arrival.key.clone(), arrival.root);
    }
    let sticky = !trust && !matches!(decision, attach::AttachDecision::RemoteIo { .. });
    let first = editor
        .lsp_state
        .attach
        .refused
        .insert(arrival.key, decision.clone())
        .is_none();
    if sticky && !first {
        return Slot::Kept;
    }
    let Some(refusal) = refusal_message(decision, &arrival.name) else {
        return Slot::Kept;
    };
    editor.world.message = match arrival.warning {
        Some(warning) => format!("{refusal} — {warning}"),
        None => refusal,
    };
    Slot::Freed
}

/// `None`: the decision refused nothing.
fn refusal_message(decision: attach::AttachDecision, name: &str) -> Option<String> {
    Some(match decision {
        attach::AttachDecision::NoServer => format!("no language server for {name}"),
        attach::AttachDecision::TrustRequired { .. } => {
            format!("lsp: {name} needs :trust for this project — :explain for details")
        }
        attach::AttachDecision::NotExecutable {
            command,
            reason,
            hint,
        } => format!("lsp: {command} {reason} — {hint}"),
        attach::AttachDecision::TrustError { .. } => {
            format!("lsp: {name} trust check failed — :explain for details")
        }
        attach::AttachDecision::SpawnFailed { .. } => {
            format!("lsp: {name} did not start — :explain for details")
        }
        attach::AttachDecision::RemoteIo { .. } => {
            format!("lsp: {name} could not start on the host — :explain for details")
        }
        attach::AttachDecision::Attached
        | attach::AttachDecision::Discovered
        | attach::AttachDecision::Reused(_)
        | attach::AttachDecision::Cancelled => return None,
    })
}

/// Attach completions reach the structured trace with their outcome
/// and any malformed-layer diagnostics (0033 §2/§3) — silence is not a
/// report. Runs at handler entry, before ownership decisions.
fn trace_attach(sink: &dyn strop_core::trace::EventSink, record: &attach::AttachRecord) {
    use strop_core::trace::{record_with, EventKind};
    record_with(sink, EventKind::JobFinished, || {
        let mut value = serde_json::json!({
            "service": "lsp",
            "result": "attach",
            "outcome": record.outcome.label(),
            "language": record.language,
            "name": record.name,
            "server": record.server,
            "target": record.target.label(),
            "root": trace::services::NativePath(record.root.clone()),
            "layers": &record.layers,
        });
        match &record.outcome {
            attach::AttachDecision::NotExecutable {
                command,
                reason,
                hint,
            } => {
                value["command"] = serde_json::json!(command);
                value["reason"] = serde_json::json!(reason);
                value["hint"] = serde_json::json!(hint);
            }
            attach::AttachDecision::SpawnFailed { reason }
            | attach::AttachDecision::RemoteIo { reason } => {
                value["reason"] = serde_json::json!(reason);
            }
            _ => {}
        }
        value
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::events::{Completion, Event, Request, MAX_SEMANTIC_EVENTS};
    use strop_core::Buffer;
    use strop_host::lsp::{Client, EventSink, Events};
    use strop_lsp::{registry::ServerSpec, LspEvent, Workspace};

    /// A server the editor never adopts (its attach was superseded) leaves
    /// nothing behind: what it said while held, a crash included, is dropped,
    /// its sink refuses the rest, and the attach ticket still ends.
    #[test]
    fn a_server_that_is_never_adopted_drops_its_held_events() {
        let mut editor = Editor::new(Buffer::from_text("x\n"));
        let root = editor.world.cwd.clone();
        let (lane, events_rx) = crate::editor::events::channel();
        editor.connect_events(crate::editor::events::TestLane::arc(lane));
        let spec = ServerSpec {
            name: "rust-analyzer",
            command: "strop-test-no-such-lsp-server",
            args: &[],
            install_hint: None,
            init_options: None,
            project_executable: false,
        };
        let (client_tx, _client_rx) = std::sync::mpsc::channel();
        let client = std::sync::Arc::new(
            Client::spawn(
                &spec,
                Workspace::Local { root: root.clone() },
                Events::from(client_tx),
                strop_host::lsp::local_command(
                    &strop_host::cap::mint_host_caps().programs,
                    &spec,
                    &root,
                )
                .unwrap(),
                strop_host::cap::mint_host_caps().files,
            )
            .expect("the client fixture starts"),
        );
        let server = client.id();
        let held = super::super::events::ServerEvents::held();
        editor.lsp_state.attach.transport.lock().unwrap().insert(
            server,
            attach::LiveTransport {
                client,
                events: held.clone(),
            },
        );
        assert!(held.post(LspEvent::Failed {
            server,
            name: "rust-analyzer".into(),
            hint: "crashed before adoption".into(),
        }));
        let ticket = editor
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .unwrap()
            .id;
        // No pending key owns the ticket: the attach was superseded.
        editor.handle_lsp_attach(AttachRecord {
            ticket,
            server: Some(server),
            language: "rust".into(),
            name: "rust-analyzer".into(),
            root,
            target: strop_core::workspace::Filesystem::Local,
            outcome: attach::AttachDecision::Attached,
            layers: Vec::new(),
        });
        assert!(!editor.scheduler.table.is_open(ticket));
        assert!(editor.lsp_state.servers.is_empty());
        assert!(editor.lsp_state.attach.transport.lock().unwrap().is_empty());
        assert!(
            !held.post(LspEvent::Ready {
                server,
                name: "rust-analyzer".into()
            }),
            "an abandoned sink refuses what follows"
        );
        // The client's retirement reports on the lane; the server's own
        // events never do.
        while let Ok(event) = events_rx.recv_timeout(std::time::Duration::from_millis(200)) {
            assert!(
                !matches!(event, Event::Completion(Completion::Lsp(_))),
                "nothing a never-adopted server said reaches the editor"
            );
        }
    }

    #[test]
    fn late_ready_and_failed_events_survive_a_full_semantic_lane() {
        let mut editor = Editor::new(Buffer::from_text("x\n"));
        let root = editor.world.cwd.clone();
        let spec = ServerSpec {
            name: "rust-analyzer",
            command: "strop-test-no-such-lsp-server",
            args: &[],
            install_hint: None,
            init_options: None,
            project_executable: false,
        };
        let (client_tx, _client_rx) = std::sync::mpsc::channel();
        let client = std::sync::Arc::new(
            Client::spawn(
                &spec,
                Workspace::Local { root: root.clone() },
                Events::from(client_tx),
                strop_host::lsp::local_command(
                    &strop_host::cap::mint_host_caps().programs,
                    &spec,
                    &root,
                )
                .unwrap(),
                strop_host::cap::mint_host_caps().files,
            )
            .expect("the late-attaching client fixture starts"),
        );
        let server = client.id();
        let events = super::super::events::ServerEvents::held();
        editor.lsp_state.attach.transport.lock().unwrap().insert(
            server,
            attach::LiveTransport {
                client,
                events: events.clone(),
            },
        );
        let ticket = editor
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .unwrap()
            .id;
        editor.lsp_state.attach.pending.insert(
            attach::AttachKey {
                target: strop_core::workspace::Filesystem::Local,
                language: "rust".into(),
                path: root.join("main.rs"),
            },
            ticket,
        );
        let (tx, rx) = crate::editor::events::channel();
        editor.connect_events(crate::editor::events::TestLane::arc(tx.clone()));
        editor.handle_lsp_attach(AttachRecord {
            ticket,
            server: Some(server),
            language: "rust".into(),
            name: "rust-analyzer".into(),
            root,
            target: strop_core::workspace::Filesystem::Local,
            outcome: attach::AttachDecision::Attached,
            layers: Vec::new(),
        });
        assert_eq!(editor.lsp_state.servers.len(), 1);

        for _ in 0..MAX_SEMANTIC_EVENTS {
            tx.send(Request::Quit).unwrap();
        }
        assert!(tx.send(Request::Quit).is_err());
        events.post(LspEvent::Ready {
            server,
            name: "rust-analyzer".into(),
        });
        events.post(LspEvent::Failed {
            server,
            name: "rust-analyzer".into(),
            hint: "install rust-analyzer".into(),
        });
        // Let the late forwarder attempt while the lane is still full. An
        // honest producer parks; draining below releases it without sleeps.
        std::thread::yield_now();

        let mut terminal = Vec::new();
        for index in 0..MAX_SEMANTIC_EVENTS + 2 {
            let event = rx
                .recv_timeout(crate::editor::test_support::PATIENCE)
                .expect("late LSP terminal events must not be stranded");
            if index < MAX_SEMANTIC_EVENTS {
                assert!(matches!(event, Event::Request(Request::Quit)));
            } else {
                terminal.push(event);
            }
        }
        let mut terminal = terminal.into_iter();
        let ready = terminal.next().unwrap();
        let failed = terminal.next().unwrap();
        assert!(matches!(
            &ready,
            Event::Completion(Completion::Lsp(LspEvent::Ready { server: id, name }))
                if *id == server && name == "rust-analyzer"
        ));
        assert!(matches!(
            &failed,
            Event::Completion(Completion::Lsp(LspEvent::Failed { server: id, hint, .. }))
                if *id == server && hint == "install rust-analyzer"
        ));

        editor.handle_app_event(ready);
        assert!(editor.lsp_state.servers[0].ready);
        editor.handle_app_event(failed);
        assert!(editor.lsp_state.servers.is_empty());
    }
}
