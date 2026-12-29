//! Shell escapes: `:!cmd` runs and displays, `|cmd` pipes a range
//! through and replaces it (helix's pipe is the better `!`). Every
//! spawn is an owned worker posting one terminal result onto the
//! event loop (0001 §3, R9 §4/§5) — the input path never waits on a
//! shell, no result mutates a buffer without owning the exact
//! request/document/revision it was admitted against, and a failed
//! or cancelled command never touches user text.

mod jobs;
mod process;
#[cfg(test)]
mod tests;

use strop_core::worker::{CancelReason, Outcome, Ticket};

use super::trace;
use super::{Document, Editor};
#[cfg(test)]
pub(crate) use jobs::ProcessOutput;
pub use jobs::{ShellIntent, ShellKey, ShellResult};
use std::collections::HashMap;

/// Structured metadata for a real-buffer `[Shell Output]` document (#1193).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellOutputMeta {
    pub(crate) command: String,
    pub(crate) exit_code: Option<i32>,
    pub(crate) failed: bool,
    pub(crate) elapsed_ms: u64,
}

/// In-flight shell jobs (`:!cmd`, `:[range]!cmd`, `:r !cmd`) and which
/// display job may still switch the active view on completion.
#[derive(Default)]
pub(crate) struct ShellState {
    pub(crate) focus: Option<strop_core::worker::WorkerId>,
    pub(crate) requests: HashMap<strop_core::worker::WorkerId, ShellIntent>,
    /// Deterministic tape monotonic_ms when each shell job started (#1193).
    pub(crate) started: HashMap<strop_core::worker::WorkerId, u64>,
    /// Structured `[Shell Output]` metadata keyed by live `DocumentId` (#1193).
    pub(crate) outputs: HashMap<strop_core::id::DocumentId, ShellOutputMeta>,
    /// `Ctrl-Z` / `:suspend` / `:stop` requests a TUI process suspend (`SIGTSTP`).
    pub(crate) suspend_requested: bool,
}

/// The shell jobs' way onto the scheduler's channel.
#[derive(Clone)]
pub(crate) struct ShellTx(crate::effect::EngineSender<super::events::EngineEvent>);

impl ShellTx {
    pub(crate) fn new(events: crate::effect::EngineSender<super::events::EngineEvent>) -> Self {
        Self(events)
    }

    pub(crate) fn deliver(&self, result: ShellResult) -> bool {
        strop_core::shutdown::ShutdownSender::deliver(
            &self.0,
            super::events::EngineEvent::Shell(Box::new(result)),
        )
    }
}

impl Editor {
    /// `:!cmd`: run `sh -c cmd` in a job; the output buffer opens
    /// when the job lands — automatically only if nothing else
    /// happened since (any input revokes the switch; the output
    /// itself always survives in the background).
    pub(crate) fn shell_run(&mut self, cmd: &str) {
        if self.remote_endpoint().is_some() {
            self.message = "remote shell commands are not supported; no local fallback".into();
            return;
        }
        let cmd = cmd.trim().to_string();
        if cmd.is_empty() {
            self.message = ":! needs a command".into();
            return;
        }
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.message = error.message;
                return;
            }
        };
        let request = issued.id;
        // the display's focus token is this request: only the newest
        // display job may still switch the view when it lands
        let intent = ShellIntent {
            ticket: Ticket {
                request,
                key: ShellKey::Display {
                    origin: self.current(),
                    revision: self.buf().revision(),
                    focus: request,
                },
            },
            command: cmd.clone(),
            cwd: self.cwd.clone(),
            original: None,
        };
        // 0056 AR08: command lines are content — the Process family's
        // classification, not an unconditional record.
        let class = crate::editor::privacy::classify(
            &self.effect_policy(),
            crate::editor::privacy::EffectFamily::Process,
            crate::editor::privacy::EffectTarget::Local,
        );
        self.trace_record(strop_core::trace::EventKind::JobStarted, || {
            match class.capture {
                strop_core::trace::ContentPolicy::Full => serde_json::json!({
                    "service":"shell","request":request.get(),
                    "command":cmd,"cwd":self.cwd.to_string_lossy(),
                }),
                strop_core::trace::ContentPolicy::Metadata => serde_json::json!({
                    "service":"shell","request":request.get(),
                    "command_bytes":cmd.len(),"cwd":self.cwd.to_string_lossy(),
                }),
            }
        });
        self.shell.focus = Some(request);
        self.shell
            .started
            .insert(request, self.tape.now().monotonic_ms);
        self.message = format!("sh: {cmd} …");
        self.launch_shell(intent, None, issued);
    }

    /// `|cmd` (visual) or `|cmd` on a normal line: pipe the range
    /// through the command; stdout replaces it (one undo unit).
    pub(crate) fn pipe_run(&mut self, start: usize, end: usize, cmd: &str) {
        if self.remote_endpoint().is_some() {
            self.message = "remote pipes are not supported; no local fallback".into();
            return;
        }
        let cmd = cmd.trim().to_string();
        if cmd.is_empty() {
            self.message = "pipe: needs a command".into();
            return;
        }
        // normalize, clamp to the document, then to char boundaries:
        // the captured range is exactly what delivery validates —
        // never the raw arguments (multibyte offsets must not slice)
        let document = self.current();
        let len = self.buf().len_bytes();
        let raw_start = start.min(end).min(len);
        let raw_end = end.max(start).min(len);
        let buf = self.buf();
        let s = buf.clamp_boundary(raw_start);
        let e = buf.clamp_boundary(raw_end);
        let original = buf.text().byte_slice(s..e).to_string();
        let revision = buf.revision();
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.message = error.message;
                return;
            }
        };
        let request = issued.id;
        let intent = ShellIntent {
            ticket: Ticket {
                request,
                key: ShellKey::Pipe {
                    document,
                    revision,
                    start: s,
                    end: e,
                },
            },
            command: cmd.clone(),
            cwd: self.cwd.clone(),
            original: Some(original),
        };
        let class = crate::editor::privacy::classify(
            &self.effect_policy(),
            crate::editor::privacy::EffectFamily::Process,
            crate::editor::privacy::EffectTarget::Local,
        );
        self.trace_record(strop_core::trace::EventKind::JobStarted, || {
            match class.capture {
                strop_core::trace::ContentPolicy::Full => serde_json::json!({
                    "service":"pipe","request":request.get(),"command":cmd,
                    "start_byte":s,"end_byte":e,"revision":revision.get(),
                }),
                strop_core::trace::ContentPolicy::Metadata => serde_json::json!({
                    "service":"pipe","request":request.get(),"command_bytes":cmd.len(),
                    "start_byte":s,"end_byte":e,"revision":revision.get(),
                }),
            }
        });
        self.message = format!("| {cmd} …");
        let input = intent.original.clone();
        self.launch_shell(intent, input, issued);
    }

    /// `:r !cmd` (vim): run the command and insert its output below the
    /// cursor line — one undo unit, cursor on the first new line.
    /// `:r FILE` is not offered: open the file and yank instead.
    pub(crate) fn read_command(&mut self, arg: &str) {
        let Some(cmd) = arg.trim().strip_prefix('!') else {
            self.message = ":r !cmd inserts a command's output; :r FILE is not supported".into();
            return;
        };
        if self.remote_endpoint().is_some() {
            self.message = "remote shell commands are not supported; no local fallback".into();
            return;
        }
        let cmd = cmd.trim().to_string();
        if cmd.is_empty() {
            self.message = ":r ! needs a command".into();
            return;
        }
        if self.buf().readonly {
            self.refuse_readonly();
            return;
        }
        let document = self.current();
        let buf = self.buf();
        let at = buf.line_end(buf.line_of(self.head()));
        let revision = buf.revision();
        let issued = match self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        {
            Ok(issued) => issued,
            Err(error) => {
                self.message = error.message;
                return;
            }
        };
        let request = issued.id;
        let intent = ShellIntent {
            ticket: Ticket {
                request,
                key: ShellKey::Read {
                    document,
                    revision,
                    at,
                },
            },
            command: cmd.clone(),
            cwd: self.cwd.clone(),
            original: None,
        };
        let class = crate::editor::privacy::classify(
            &self.effect_policy(),
            crate::editor::privacy::EffectFamily::Process,
            crate::editor::privacy::EffectTarget::Local,
        );
        self.trace_record(strop_core::trace::EventKind::JobStarted, || {
            match class.capture {
                strop_core::trace::ContentPolicy::Full => serde_json::json!({
                    "service":"read","request":request.get(),"command":cmd,
                    "at_byte":at,"revision":revision.get(),
                }),
                strop_core::trace::ContentPolicy::Metadata => serde_json::json!({
                    "service":"read","request":request.get(),"command_bytes":cmd.len(),
                    "at_byte":at,"revision":revision.get(),
                }),
            }
        });
        self.message = format!(":r !{cmd} …");
        self.launch_shell(intent, None, issued);
    }

    /// Register the intent, then launch the worker against its exact
    /// ticket — registration before launch, one terminal result per
    /// request, panic and thread-start failures included.
    fn launch_shell(
        &mut self,
        intent: ShellIntent,
        input: Option<String>,
        issued: crate::effect::Ticket,
    ) {
        let request = intent.ticket.request;
        let command = intent.command.clone();
        let cwd = intent.cwd.clone();
        let ticket = intent.ticket.clone();
        let operation = match ticket.key {
            ShellKey::Display { .. } => "shell.display",
            ShellKey::Pipe { .. } => "shell.pipe",
            ShellKey::Read { .. } => "shell.read",
        };
        // the tape records the whole intent, as it did before tickets
        let recorded = intent.clone();
        self.shell.requests.insert(request, intent);
        let tx = self.shell_tx.clone();
        let process_port = self.process_port();
        let job =
            crate::effect::EngineJob::spawning(operation, &recorded, move |runtime, failure| {
                if let Some(failure) = failure {
                    tx.deliver(ShellResult {
                        ticket,
                        outcome: Outcome::failed(failure.kind, failure.message),
                    });
                    return None;
                }
                Some(strop_core::worker::spawn_with(
                    runtime,
                    "strop-shell",
                    move |outcome| {
                        tx.deliver(ShellResult { ticket, outcome });
                    },
                    move |token| {
                        if token.is_cancelled() {
                            return Outcome::Cancelled(CancelReason::OwnerClosed);
                        }
                        process::run_shell(&*process_port, &command, &cwd, input, &token)
                    },
                ))
            })
            .key_only();
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.tape);
    }

    /// Any subsequent user input revokes a pending display switch —
    /// the output buffer still lands, but in the background (Main
    /// calls this at `feed_inner` entry; the `:!`/`|` dispatch that
    /// wants the switch registers afterwards and re-arms it).
    pub(crate) fn revoke_shell_focus(&mut self) {
        self.shell.focus = None;
    }

    /// Structured `[Shell Output]` metadata for `doc`, if any (#1193).
    pub(crate) fn shell_output_meta(
        &self,
        doc: strop_core::id::DocumentId,
    ) -> Option<&ShellOutputMeta> {
        self.shell.outputs.get(&doc)
    }

    /// Structured `[Shell Output]` metadata for the current document, if any (#1193).
    pub(crate) fn current_shell_output(&self) -> Option<&ShellOutputMeta> {
        self.shell_output_meta(self.current())
    }

    /// `R` inside a `[Shell Output]` buffer reruns its command (#1193).
    pub(crate) fn rerun_shell_output(&mut self) {
        let Some(command) = self.current_shell_output().map(|meta| meta.command.clone()) else {
            return;
        };
        self.shell_run(&command);
    }

    /// `gf` inside a `[Shell Output]` buffer jumps to the `path:line[:col]`
    /// target under the cursor (or first link on the current line) (#1193).
    pub(crate) fn jump_shell_target(&mut self) -> bool {
        if self.current_shell_output().is_none() {
            return false;
        }
        let head = self.head();
        let line_idx = self.buf().line_of(head);
        let line_start = self.buf().line_start(line_idx);
        let line_end = self.buf().line_end(line_idx);
        let line = self
            .buf()
            .slice_string(strop_core::Range::charwise(line_start, line_end));
        let rel_byte = head.saturating_sub(line_start);
        let Some(target) = crate::view::rows::shell::target_at_byte(&line, rel_byte) else {
            self.message = "no file:line target on this line".into();
            return true;
        };
        self.request_user_open(
            &target.path,
            super::io::OpenIntent::Grep {
                line: strop_core::id::LineIndex::new(target.line.saturating_sub(1)),
                column: strop_core::id::ByteColumn::new(target.col.unwrap_or(1).saturating_sub(1)),
            },
        );
        true
    }

    /// A closed document invalidates its pipe owners (a reused arena
    /// slot must never receive a stale replacement) and any display
    /// focus aimed at it. Display output requests survive — their
    /// buffers are editor-owned. Main calls this from the document
    /// close path before removal.
    pub(crate) fn shell_document_closed(&mut self, document: strop_core::id::DocumentId) {
        self.shell.outputs.remove(&document);
        if let Some(focus) = self.shell.focus {
            let origin_lost = self
                .shell
                .requests
                .get(&focus)
                .is_some_and(|intent| {
                    matches!(&intent.ticket.key, ShellKey::Display { origin, .. } if *origin == document)
                });
            if origin_lost {
                self.shell.focus = None;
            }
        }
        let stale: Vec<_> = self
            .shell
            .requests
            .values()
            .filter(|intent| {
                matches!(&intent.ticket.key, ShellKey::Pipe { document: d, .. } if *d == document)
            })
            .map(|intent| intent.ticket.request)
            .collect();
        for request in stale {
            self.shell.requests.remove(&request);
            self.scheduler.cancel(request, CancelReason::OwnerClosed);
        }
    }

    /// One shell job result (TUI events land here directly — 0018).
    /// The registry is the gate: only the exact admitted ticket may
    /// publish, exactly once; duplicates and stale results only trace
    /// their rejection.
    pub(crate) fn handle_shell_result(&mut self, result: ShellResult) {
        trace::services::shell(&*self.scheduler.trace_sink, &result);
        let request = result.ticket.request;
        if !self.end_engine_ticket(request, &result.outcome) {
            return;
        }
        if !self
            .shell
            .requests
            .get(&request)
            .is_some_and(|intent| intent.ticket == result.ticket)
        {
            trace::services::rejected(
                &*self.scheduler.trace_sink,
                "shell",
                "request already settled or cancelled",
            );
            return;
        }
        let Some(intent) = self.shell.requests.remove(&request) else {
            return;
        };
        let elapsed_ms = self.shell.started.remove(&request).map_or(0, |start| {
            self.tape.now().monotonic_ms.saturating_sub(start)
        });
        if self.docs.is_empty() {
            return;
        }
        match intent.ticket.key {
            ShellKey::Display {
                origin,
                revision,
                focus,
            } => {
                let may_focus = self.shell.focus == Some(focus)
                    && self.current() == origin
                    && self
                        .docs
                        .get(origin)
                        .is_some_and(|d| d.buf().revision() == revision);
                if self.shell.focus == Some(focus) {
                    self.shell.focus = None;
                }
                let (output, status, exit_code, failed) = match result.outcome {
                    Outcome::Success(output) => {
                        (output, "completed (exit 0)".to_string(), Some(0), false)
                    }
                    Outcome::Failed { failure, partial } => {
                        let code = parse_exit_code(&failure.message);
                        (
                            partial.unwrap_or_default(),
                            format!("failed: {}", failure.message),
                            code,
                            true,
                        )
                    }
                    // cancellation revoked publication: no buffer, no switch
                    Outcome::Cancelled(_) => return,
                };
                let command = strop_core::layout::printable_text(intent.command.as_str());
                let cwd = strop_core::layout::printable_text(intent.cwd.to_string_lossy());
                let status = strop_core::layout::printable_text(status);
                let mut text = format!(
                    "shell — {status}\ncommand: {command}\ncwd: {cwd}\n\n--- stdout ---\n{}",
                    output.stdout,
                );
                if !output.stderr.is_empty() {
                    text.push_str("\n--- stderr ---\n");
                    text.push_str(&output.stderr);
                }
                let mut buffer = strop_core::Buffer::from_text(&text);
                buffer.name = Some(format!("sh: {}", intent.command));
                let meta = ShellOutputMeta {
                    command: intent.command.clone(),
                    exit_code,
                    failed,
                    elapsed_ms,
                };
                let doc_id = if may_focus {
                    self.open_temporary_output(buffer)
                } else {
                    match self.insert_document(Document::output(buffer)) {
                        Ok(doc) => {
                            self.mru.push(doc);
                            Some(doc)
                        }
                        Err(_) => {
                            self.message = "document identity space exhausted".into();
                            None
                        }
                    }
                };
                if let Some(doc_id) = doc_id {
                    self.shell.outputs.insert(doc_id, meta);
                }
                self.generation += 1;
                if may_focus {
                    self.message = format!("sh: {status} — q closes");
                }
            }
            ShellKey::Pipe {
                document,
                revision,
                start,
                end,
            } => {
                let Some(doc) = self.docs.get(document) else {
                    trace::services::rejected(
                        &*self.scheduler.trace_sink,
                        "shell",
                        "pipe document closed",
                    );
                    return;
                };
                if doc.buf().revision() != revision {
                    if self.current() == document {
                        self.message = "pipe: text changed under the job — skipped".into();
                    }
                    trace::services::rejected(
                        &*self.scheduler.trace_sink,
                        "shell",
                        "pipe revision changed",
                    );
                    return;
                }
                if doc.buf().readonly {
                    if self.current() == document {
                        self.message = "pipe: readonly buffer".into();
                    }
                    trace::services::rejected(
                        &*self.scheduler.trace_sink,
                        "shell",
                        "pipe readonly buffer",
                    );
                    return;
                }
                let output = match result.outcome {
                    Outcome::Success(output) => output.stdout,
                    Outcome::Failed { failure, partial } => {
                        // a failed command never touches the source —
                        // its stderr explains itself in the message line
                        if self.current() == document {
                            let detail = partial
                                .as_ref()
                                .map(|partial| partial.stderr.trim())
                                .filter(|stderr| !stderr.is_empty())
                                .unwrap_or(&failure.message);
                            self.message = format!("pipe failed: {detail}");
                        }
                        trace::services::rejected(
                            &*self.scheduler.trace_sink,
                            "shell",
                            "pipe command failed",
                        );
                        return;
                    }
                    Outcome::Cancelled(_) => return,
                };
                let Some(original) = intent.original else {
                    trace::services::rejected(
                        &*self.scheduler.trace_sink,
                        "shell",
                        "pipe intent lost its captured text",
                    );
                    return;
                };
                // never clobber: the range must still hold what we piped
                let buf = &doc.buf();
                if end > buf.len_bytes()
                    || !buf.is_boundary(start)
                    || !buf.is_boundary(end)
                    || buf.text().byte_slice(start..end) != original.as_str()
                {
                    if self.current() == document {
                        self.message = "pipe: text changed under the job — skipped".into();
                    }
                    trace::services::rejected(
                        &*self.scheduler.trace_sink,
                        "shell",
                        "pipe range changed",
                    );
                    return;
                }
                // linewise ranges keep their newline; charwise gets
                // the command's trailing newline trimmed
                let replacement = if original.ends_with('\n') {
                    output
                } else {
                    output.strip_suffix('\n').unwrap_or(&output).to_owned()
                };
                // one atomic range replacement against the captured
                // revision — one undo unit for the whole pipe
                let edits = vec![strop_core::Replacement::new(
                    strop_core::Range::charwise(start, end),
                    replacement,
                )];
                if let Err(error) = self.apply(document, revision, edits, false) {
                    if self.current() == document {
                        self.message = format!("pipe: {error}");
                    }
                    trace::services::rejected(
                        &*self.scheduler.trace_sink,
                        "shell",
                        "pipe replacement rejected",
                    );
                    return;
                }
                if document == self.current() {
                    self.set_head(self.buf().clamp_boundary(start));
                    self.clamp_cursor();
                    self.flash(strop_core::Range::charwise(self.head(), self.head()));
                    self.message = "piped".into();
                }
            }
            ShellKey::Read {
                document,
                revision,
                at,
            } => {
                let Some(doc) = self.docs.get(document) else {
                    trace::services::rejected(
                        &*self.scheduler.trace_sink,
                        "shell",
                        "read document closed",
                    );
                    return;
                };
                if doc.buf().revision() != revision {
                    if self.current() == document {
                        self.message = ":r: text changed under the job — skipped".into();
                    }
                    trace::services::rejected(
                        &*self.scheduler.trace_sink,
                        "shell",
                        "read revision changed",
                    );
                    return;
                }
                let output = match result.outcome {
                    Outcome::Success(output) => output.stdout,
                    Outcome::Failed { failure, partial } => {
                        if self.current() == document {
                            let detail = partial
                                .as_ref()
                                .map(|partial| partial.stderr.trim())
                                .filter(|stderr| !stderr.is_empty())
                                .unwrap_or(&failure.message);
                            self.message = format!(":r failed: {detail}");
                        }
                        trace::services::rejected(
                            &*self.scheduler.trace_sink,
                            "shell",
                            "read command failed",
                        );
                        return;
                    }
                    Outcome::Cancelled(_) => return,
                };
                // New lines after the cursor line: the insertion sits
                // before that line's own newline, so the text keeps it.
                let mut text = String::with_capacity(output.len() + 1);
                text.push('\n');
                text.push_str(output.trim_end_matches('\n'));
                let edits = vec![strop_core::Replacement::new(
                    strop_core::Range::charwise(at, at),
                    text,
                )];
                if let Err(error) = self.apply(document, revision, edits, false) {
                    if self.current() == document {
                        self.message = format!(":r: {error}");
                    }
                    trace::services::rejected(
                        &*self.scheduler.trace_sink,
                        "shell",
                        "read insertion rejected",
                    );
                    return;
                }
                if document == self.current() {
                    self.set_head(self.buf().clamp_boundary(at + 1));
                    self.clamp_cursor();
                    self.message = format!("read {} lines", output.lines().count());
                }
            }
        }
    }
}

/// Extract the numeric exit code from `std::process::ExitStatus` Display text
/// (e.g. `"process exited with exit status: 101"` -> `Some(101)`).
fn parse_exit_code(message: &str) -> Option<i32> {
    message
        .rsplit_once(':')
        .map(|(_, tail)| tail.trim())
        .or_else(|| message.split_whitespace().last())
        .and_then(|token| {
            token
                .trim_matches(|c: char| !c.is_ascii_digit() && c != '-')
                .parse::<i32>()
                .ok()
        })
}
