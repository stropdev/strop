//! Attach completion handling: outcome publication, refusal and sticky
//! bookkeeping, per-project warm status rows, and the status-line
//! message for every decision — silence is not a report.
use super::super::super::picker::ProjectStatus;
use super::super::attach::AttachRecord;
use super::super::*;
use super::layer_suffix;
use std::sync::mpsc::channel;

impl Editor {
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
        trace_attach(&record);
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
            trace::services::rejected("lsp", "attach completion superseded");
            self.retire_superseded_transport(record.server);
            return;
        };
        self.lsp_state.attach.pending.remove(&key);
        // Warm-up completions feed per-project status rows (0063 §2);
        // document attach completions already have the status line.
        let warm = self.lsp_state.attach.warm_attempts.remove(&key);
        if key.target != record.target
            || key.language != record.language
            || (member.is_some()
                && matches!(
                    record.outcome,
                    attach::AttachDecision::Attached
                        | attach::AttachDecision::Discovered
                        | attach::AttachDecision::Reused(_)
                )
                && !key.path.starts_with(&record.root))
        {
            self.retire_superseded_transport(record.server);
            trace::services::rejected("lsp", "attach result differs from its requested workspace");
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
        let warning = layer_suffix(&layers);
        match outcome {
            attach::AttachDecision::Cancelled => {}
            attach::AttachDecision::Reused(server) => {
                if let Some(job) = &member {
                    if self.lsp_state.attach.attached.iter().any(|a| {
                        a.server == server
                            && a.target == target
                            && a.language == language
                            && a.root == root
                    }) && self.lsp_state.attach.members.servers.contains_key(&server)
                    {
                        self.lsp_accept_member_file(job, &key, server);
                        if warm {
                            self.record_project_status(
                                key.path.clone(),
                                ProjectStatus::healthy(&language),
                            );
                        }
                    }
                }
            }
            attach::AttachDecision::Attached | attach::AttachDecision::Discovered => {
                let Some(server) = server else { return };
                self.lsp_state.attach.refused.remove(&key);
                // Discovery only spawned a replacement. Keep the old
                // failure visible and explainable until this server Ready.
                if let Some(existing) = self.lsp_state.attach.attached.iter().find(|attachment| {
                    attachment.language == language
                        && attachment.root == root
                        && attachment.target == target
                        // An ordinary ancestor config may already serve other
                        // documents. Never adopt its unverified process (or
                        // replace their binding); the certified cold placement
                        // is usable only for its explicitly observed files.
                        && (warm || member.is_some() == self.lsp_state.attach.members.servers.contains_key(&attachment.server))
                }).map(|a| a.server) {
                    self.retire_superseded_transport(Some(server));
                    if let Some(job) = &member {
                        // Concurrent warm/cold discoveries can finish in either
                        // order. A different launch configuration is not reuse.
                        if self.lsp_state.attach.members.servers.get(&existing)
                            .is_none_or(|w| w.get() != job.witness.get()) {
                            if warm {
                                let conflict = attach::AttachDecision::SpawnFailed { reason: "another placement owns this root".into() };
                                self.record_project_status(key.path.clone(), ProjectStatus::from_decision(&conflict, &language));
                            }
                            self.lsp_warm_progress();
                            return;
                        }
                        self.lsp_accept_member_file(job, &key, existing);
                    }
                    if warm { self.record_project_status(key.path.clone(), ProjectStatus::healthy(&language)); }
                    self.lsp_did_open_document(self.current());
                    self.lsp_reopen_restarted(&language, &root, &target);
                    self.lsp_warm_progress();
                    return;
                }
                if warm {
                    self.record_project_status(key.path.clone(), ProjectStatus::healthy(&language));
                }
                // The placement exists before any didOpen resolves
                // against it — live and replayed alike.
                self.lsp_state.attach.attached.push(attach::Attachment {
                    language: language.clone(),
                    root: root.clone(),
                    server,
                    target: target.clone(),
                });
                match warning {
                    Some(warning) => self.message = format!("lsp: {warning}"),
                    None => self.message = format!("lsp: {name} starting"),
                }
                let transport = self
                    .lsp_state
                    .attach
                    .transport
                    .lock()
                    .ok()
                    .and_then(|mut table| table.remove(&server));
                match transport {
                    Some(attach::LiveTransport { client, rx }) => {
                        // TUI: forward like every late-attaching server.
                        if let Some(app_tx) = &self.app_tx {
                            let tx = app_tx.clone();
                            std::thread::spawn(move || {
                                while let Ok(event) = rx.recv() {
                                    if tx
                                        .send_blocking(crate::editor::events::Completion::Lsp(
                                            event,
                                        ))
                                        .is_err()
                                    {
                                        break;
                                    }
                                }
                            });
                            let (_, empty) = channel();
                            self.lsp_servers.push(LspServer {
                                id: server,
                                name: name.clone(),
                                language: language.clone(),
                                root: root.clone(),
                                target: target.clone(),
                                client: Some(client),
                                rx: empty,
                                ready: false,
                            });
                        } else {
                            self.lsp_servers.push(LspServer {
                                id: server,
                                name: name.clone(),
                                language: language.clone(),
                                root: root.clone(),
                                target: target.clone(),
                                client: Some(client),
                                rx,
                                ready: false,
                            });
                        }
                    }
                    None => {
                        // Replayed server: identity only, replies arrive
                        // through the injected event stream.
                        self.lsp_servers.push(LspServer {
                            id: server,
                            name: name.clone(),
                            language: language.clone(),
                            root: root.clone(),
                            target: target.clone(),
                            client: None,
                            rx: channel().1,
                            ready: false,
                        });
                    }
                }
                if let Some(job) = &member {
                    self.lsp_state
                        .attach
                        .members
                        .servers
                        .insert(server, job.witness.clone());
                    self.lsp_accept_member_file(job, &key, server);
                }
                self.lsp_did_open_document(self.current());
                self.lsp_reopen_restarted(&language, &root, &target);
            }
            decision => {
                if warm {
                    self.record_project_status(
                        key.path.clone(),
                        ProjectStatus::from_decision(&decision, &language),
                    );
                }
                if matches!(
                    decision,
                    attach::AttachDecision::TrustRequired { .. }
                        | attach::AttachDecision::TrustError { .. }
                ) {
                    self.lsp_state
                        .attach
                        .trust_roots
                        .insert(key.clone(), root.clone());
                }
                let sticky = !matches!(
                    decision,
                    attach::AttachDecision::TrustRequired { .. }
                        | attach::AttachDecision::TrustError { .. }
                        | attach::AttachDecision::RemoteIo { .. }
                );
                let first = self
                    .lsp_state
                    .attach
                    .refused
                    .insert(key, decision.clone())
                    .is_none();
                if sticky && !first {
                    return;
                }
                self.message = match decision {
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
                    | attach::AttachDecision::Cancelled => {
                        unreachable!("matched above")
                    }
                };
                if let Some(warning) = warning {
                    self.message = format!("{} — {}", self.message, warning);
                }
            }
        }
        // A completion freed a warm-up slot: keep the bounded queue
        // moving (0063 §2).
        self.lsp_warm_progress();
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
        if let Some(attach::LiveTransport { client, .. }) = transport {
            // Joining never blocks the input thread (same policy as
            // lsp_failed).
            std::thread::spawn(move || {
                client.shutdown();
                client.wait(std::time::Duration::from_secs(2));
            });
        }
    }
}

/// Attach completions reach the structured trace with their outcome
/// and any malformed-layer diagnostics (0033 §2/§3) — silence is not a
/// report. Runs at handler entry, before ownership decisions.
fn trace_attach(record: &attach::AttachRecord) {
    use strop_trace_io::{record_with, EventKind};
    record_with(EventKind::JobFinished, || {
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
    use strop_lsp::{registry::ServerSpec, LspEvent, Workspace};
    use strop_lsp_io::Client;

    #[test]
    fn late_ready_and_failed_events_survive_a_full_semantic_lane() {
        let mut editor = Editor::new(Buffer::from_text("x\n"));
        let root = editor.cwd.clone();
        let spec = ServerSpec {
            name: "rust-analyzer",
            command: "strop-test-no-such-lsp-server",
            args: &[],
            install_hint: None,
            init_options: None,
            project_executable: false,
        };
        let (client_tx, _client_rx) = channel();
        let client = Client::spawn(
            &spec,
            Workspace::Local { root: root.clone() },
            client_tx,
            spec.local_command(&root),
        )
        .expect("the late-attaching client fixture starts");
        let server = client.id();
        let (server_tx, server_rx) = channel();
        editor.lsp_state.attach.transport.lock().unwrap().insert(
            server,
            attach::LiveTransport {
                client,
                rx: server_rx,
            },
        );
        let ticket = editor
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .unwrap()
            .id;
        editor.lsp_state.attach.pending.insert(
            attach::AttachKey {
                target: strop_workspace::Filesystem::Local,
                language: "rust".into(),
                path: root.join("main.rs"),
            },
            ticket,
        );
        let (tx, rx) = crate::editor::events::channel();
        editor.app_tx = Some(tx.clone());
        editor.handle_lsp_attach(AttachRecord {
            ticket,
            server: Some(server),
            language: "rust".into(),
            name: "rust-analyzer".into(),
            root,
            target: strop_workspace::Filesystem::Local,
            outcome: attach::AttachDecision::Attached,
            layers: Vec::new(),
        });
        assert_eq!(editor.lsp_servers.len(), 1);

        for _ in 0..MAX_SEMANTIC_EVENTS {
            tx.send(Request::Quit).unwrap();
        }
        assert!(tx.send(Request::Quit).is_err());
        server_tx
            .send(LspEvent::Ready {
                server,
                name: "rust-analyzer".into(),
            })
            .unwrap();
        server_tx
            .send(LspEvent::Failed {
                server,
                name: "rust-analyzer".into(),
                hint: "install rust-analyzer".into(),
            })
            .unwrap();
        drop(server_tx);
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
        assert!(editor.lsp_servers[0].ready);
        editor.handle_app_event(failed);
        assert!(editor.lsp_servers.is_empty());
    }
}
