//! Shell feature reducer: `:!cmd`, `:[range]!cmd`, `:r !cmd`, and `[Shell Output]`
//! buffers (`#501`, RFC D3).
//!
//! Runs purely against [`World`] and [`StepOut`] — never names `Editor`, never
//! launches threads directly, and routes cross-feature work (`gf`, buffer edits,
//! output-buffer focus) through typed [`Intent`]s and [`ReducerEffect`]s.

pub(crate) mod jobs;
pub(crate) mod process;

use std::collections::HashMap;

use strop_core::id::DocumentId;
use strop_core::trace::{record_with, ContentPolicy, EventKind, EventSink};
use strop_core::worker::{CancelReason, Failure, Outcome, Ticket, WorkerId};

#[cfg(test)]
pub(crate) use jobs::ProcessOutput;
pub use jobs::{ShellIntent, ShellKey, ShellResult};

use super::{Intent, ReducerEffect, StepOut};
use crate::world::privacy::{classify, EffectFamily, EffectPolicy, EffectTarget};
use crate::world::trace::rejected;
use crate::world::World;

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
    pub(crate) focus: Option<WorkerId>,
    pub(crate) requests: HashMap<WorkerId, ShellIntent>,
    /// Deterministic tape monotonic_ms when each shell job started (#1193).
    pub(crate) started: HashMap<WorkerId, u64>,
    /// Structured `[Shell Output]` metadata keyed by live `DocumentId` (#1193).
    pub(crate) outputs: HashMap<DocumentId, ShellOutputMeta>,
    /// `Ctrl-Z` / `:suspend` / `:stop` requests a TUI process suspend (`SIGTSTP`).
    pub(crate) suspend_requested: bool,
    /// `:detach` requests detaching the current client from a `session serve` editor (#1100).
    pub(crate) detach_requested: bool,
}

impl ShellState {
    /// `:!cmd`: run `sh -c cmd` in a job; the output buffer opens
    /// when the job lands — automatically only if nothing else
    /// happened since (any input revokes the switch; the output
    /// itself always survives in the background).
    pub(crate) fn run(
        &mut self,
        world: &mut World,
        trace_sink: &dyn EventSink,
        policy: EffectPolicy,
        cmd: &str,
        issue_read: impl FnOnce() -> Result<crate::effect::Ticket, Failure>,
        out: &mut StepOut,
    ) {
        if world.remote_endpoint().is_some() {
            world.message = "remote shell commands are not supported; no local fallback".into();
            return;
        }
        let cmd = cmd.trim().to_string();
        if cmd.is_empty() {
            world.message = ":! needs a command".into();
            return;
        }
        let issued = match issue_read() {
            Ok(issued) => issued,
            Err(error) => {
                world.message = error.message;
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
                    origin: world.current(),
                    revision: world.buf().revision(),
                    focus: request,
                },
            },
            command: cmd.clone(),
            cwd: world.cwd.clone(),
            original: None,
        };
        // 0056 AR08: command lines are content — the Process family's
        // classification, not an unconditional record.
        let class = classify(&policy, EffectFamily::Process, EffectTarget::Local);
        record_with(trace_sink, EventKind::JobStarted, || match class.capture {
            ContentPolicy::Full => serde_json::json!({
                "service":"shell","request":request.get(),
                "command":cmd,"cwd":world.cwd.to_string_lossy(),
            }),
            ContentPolicy::Metadata => serde_json::json!({
                "service":"shell","request":request.get(),
                "command_bytes":cmd.len(),"cwd":world.cwd.to_string_lossy(),
            }),
        });
        self.focus = Some(request);
        self.started.insert(request, world.tape.now().monotonic_ms);
        world.message = format!("sh: {cmd} …");
        self.register_launch(issued, intent, None, out);
    }

    /// `|cmd` (visual) or `|cmd` on a normal line: pipe the range
    /// through the command; stdout replaces it (one undo unit).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pipe_run(
        &mut self,
        world: &mut World,
        trace_sink: &dyn EventSink,
        policy: EffectPolicy,
        start: usize,
        end: usize,
        cmd: &str,
        issue_read: impl FnOnce() -> Result<crate::effect::Ticket, Failure>,
        out: &mut StepOut,
    ) {
        if world.remote_endpoint().is_some() {
            world.message = "remote pipes are not supported; no local fallback".into();
            return;
        }
        let cmd = cmd.trim().to_string();
        if cmd.is_empty() {
            world.message = "pipe: needs a command".into();
            return;
        }
        // normalize, clamp to the document, then to char boundaries:
        // the captured range is exactly what delivery validates —
        // never the raw arguments (multibyte offsets must not slice)
        let document = world.current();
        let len = world.buf().len_bytes();
        let raw_start = start.min(end).min(len);
        let raw_end = end.max(start).min(len);
        let buf = world.buf();
        let s = buf.clamp_boundary(raw_start);
        let e = buf.clamp_boundary(raw_end);
        let original = buf.text().byte_slice(s..e).to_string();
        let revision = buf.revision();
        let issued = match issue_read() {
            Ok(issued) => issued,
            Err(error) => {
                world.message = error.message;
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
            cwd: world.cwd.clone(),
            original: Some(original),
        };
        let class = classify(&policy, EffectFamily::Process, EffectTarget::Local);
        record_with(trace_sink, EventKind::JobStarted, || match class.capture {
            ContentPolicy::Full => serde_json::json!({
                "service":"pipe","request":request.get(),"command":cmd,
                "start_byte":s,"end_byte":e,"revision":revision.get(),
            }),
            ContentPolicy::Metadata => serde_json::json!({
                "service":"pipe","request":request.get(),"command_bytes":cmd.len(),
                "start_byte":s,"end_byte":e,"revision":revision.get(),
            }),
        });
        world.message = format!("| {cmd} …");
        let input = intent.original.clone();
        self.register_launch(issued, intent, input, out);
    }

    /// `:r !cmd` (vim): run the command and insert its output below the
    /// cursor line — one undo unit, cursor on the first new line.
    /// `:r FILE` is not offered: open the file and yank instead.
    pub(crate) fn read_command(
        &mut self,
        world: &mut World,
        trace_sink: &dyn EventSink,
        policy: EffectPolicy,
        arg: &str,
        issue_read: impl FnOnce() -> Result<crate::effect::Ticket, Failure>,
        out: &mut StepOut,
    ) {
        let Some(cmd) = arg.trim().strip_prefix('!') else {
            world.message = ":r !cmd inserts a command's output; :r FILE is not supported".into();
            return;
        };
        if world.remote_endpoint().is_some() {
            world.message = "remote shell commands are not supported; no local fallback".into();
            return;
        }
        let cmd = cmd.trim().to_string();
        if cmd.is_empty() {
            world.message = ":r ! needs a command".into();
            return;
        }
        if world.buf().readonly {
            out.intent(Intent::RefuseReadonly);
            return;
        }
        let document = world.current();
        let buf = world.buf();
        let at = buf.line_end(buf.line_of(world.head()));
        let revision = buf.revision();
        let issued = match issue_read() {
            Ok(issued) => issued,
            Err(error) => {
                world.message = error.message;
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
            cwd: world.cwd.clone(),
            original: None,
        };
        let class = classify(&policy, EffectFamily::Process, EffectTarget::Local);
        record_with(trace_sink, EventKind::JobStarted, || match class.capture {
            ContentPolicy::Full => serde_json::json!({
                "service":"read","request":request.get(),"command":cmd,
                "at_byte":at,"revision":revision.get(),
            }),
            ContentPolicy::Metadata => serde_json::json!({
                "service":"read","request":request.get(),"command_bytes":cmd.len(),
                "at_byte":at,"revision":revision.get(),
            }),
        });
        world.message = format!(":r !{cmd} …");
        self.register_launch(issued, intent, None, out);
    }

    fn register_launch(
        &mut self,
        ticket: crate::effect::Ticket,
        intent: ShellIntent,
        input: Option<String>,
        out: &mut StepOut,
    ) {
        self.requests.insert(intent.ticket.request, intent.clone());
        out.effect(ReducerEffect::LaunchShell {
            ticket,
            intent,
            input,
        });
    }

    /// Any subsequent user input revokes a pending display switch —
    /// the output buffer still lands, but in the background.
    pub(crate) fn revoke_focus(&mut self) {
        self.focus = None;
    }

    /// Structured `[Shell Output]` metadata for `doc`, if any (#1193).
    pub(crate) fn output_meta(&self, doc: DocumentId) -> Option<&ShellOutputMeta> {
        self.outputs.get(&doc)
    }

    /// Structured `[Shell Output]` metadata for the current document, if any (#1193).
    pub(crate) fn current_output(&self, world: &World) -> Option<&ShellOutputMeta> {
        self.output_meta(world.current())
    }

    /// `R` inside a `[Shell Output]` buffer reruns its command (#1193).
    pub(crate) fn rerun_output(
        &mut self,
        world: &mut World,
        trace_sink: &dyn EventSink,
        policy: EffectPolicy,
        issue_read: impl FnOnce() -> Result<crate::effect::Ticket, Failure>,
        out: &mut StepOut,
    ) {
        let Some(command) = self.current_output(world).map(|meta| meta.command.clone()) else {
            return;
        };
        self.run(world, trace_sink, policy, &command, issue_read, out);
    }

    /// `gf` inside a `[Shell Output]` buffer jumps to the `path:line[:col]`
    /// target under the cursor (or first link on the current line) (#1193).
    pub(crate) fn jump_target(&self, world: &mut World, out: &mut StepOut) -> bool {
        if self.current_output(world).is_none() {
            return false;
        }
        let head = world.head();
        let line_idx = world.buf().line_of(head);
        let line_start = world.buf().line_start(line_idx);
        let line_end = world.buf().line_end(line_idx);
        let line = world
            .buf()
            .slice_string(strop_core::Range::charwise(line_start, line_end));
        let rel_byte = head.saturating_sub(line_start);
        let Some(target) = crate::view::rows::shell::target_at_byte(&line, rel_byte) else {
            world.message = "no file:line target on this line".into();
            return true;
        };
        out.intent(Intent::OpenUserPath {
            path: target.path,
            intent: super::files::io::OpenIntent::Grep {
                line: strop_core::id::LineIndex::new(target.line.saturating_sub(1)),
                column: strop_core::id::ByteColumn::new(target.col.unwrap_or(1).saturating_sub(1)),
            },
        });
        true
    }

    /// A closed document invalidates its pipe owners (a reused arena
    /// slot must never receive a stale replacement) and any display
    /// focus aimed at it. Display output requests survive — their
    /// buffers are editor-owned.
    pub(crate) fn document_closed(&mut self, document: DocumentId, out: &mut StepOut) {
        self.outputs.remove(&document);
        if let Some(focus) = self.focus {
            let origin_lost = self.requests.get(&focus).is_some_and(|intent| {
                matches!(&intent.ticket.key, ShellKey::Display { origin, .. } if *origin == document)
            });
            if origin_lost {
                self.focus = None;
            }
        }
        let stale: Vec<_> = self
            .requests
            .values()
            .filter(|intent| {
                matches!(&intent.ticket.key, ShellKey::Pipe { document: d, .. } if *d == document)
            })
            .map(|intent| intent.ticket.request)
            .collect();
        for request in stale {
            self.requests.remove(&request);
            out.effect(ReducerEffect::CancelTicket {
                request,
                reason: CancelReason::OwnerClosed,
            });
        }
    }

    /// Publish one admitted shell completion after its ticket has ended.
    pub(crate) fn handle_result(
        &mut self,
        world: &mut World,
        trace_sink: &dyn EventSink,
        result: ShellResult,
        out: &mut StepOut,
    ) {
        let request = result.ticket.request;
        if !self
            .requests
            .get(&request)
            .is_some_and(|intent| intent.ticket == result.ticket)
        {
            rejected(trace_sink, "shell", "request already settled or cancelled");
            return;
        }
        let Some(intent) = self.requests.remove(&request) else {
            return;
        };
        let elapsed_ms = self.started.remove(&request).map_or(0, |start| {
            world.tape.now().monotonic_ms.saturating_sub(start)
        });
        if world.docs.is_empty() {
            return;
        }
        match intent.ticket.key {
            ShellKey::Display {
                origin,
                revision,
                focus,
            } => self.handle_display(
                world,
                origin,
                revision,
                focus,
                intent,
                result.outcome,
                elapsed_ms,
                out,
            ),
            ShellKey::Pipe {
                document,
                revision,
                start,
                end,
            } => self.handle_pipe(
                world,
                trace_sink,
                document,
                revision,
                start,
                end,
                intent.original,
                result.outcome,
                out,
            ),
            ShellKey::Read {
                document,
                revision,
                at,
            } => self.handle_read(
                world,
                trace_sink,
                document,
                revision,
                at,
                result.outcome,
                out,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_display(
        &mut self,
        world: &World,
        origin: DocumentId,
        revision: strop_core::id::BufferRevision,
        focus: WorkerId,
        intent: ShellIntent,
        outcome: Outcome<jobs::ProcessOutput>,
        elapsed_ms: u64,
        out: &mut StepOut,
    ) {
        let may_focus = self.focus == Some(focus)
            && world.current() == origin
            && world
                .docs
                .get(origin)
                .is_some_and(|d| d.buf().revision() == revision);
        if self.focus == Some(focus) {
            self.focus = None;
        }
        let (output, status, exit_code, failed) = match outcome {
            Outcome::Success(output) => (output, "completed (exit 0)".to_string(), Some(0), false),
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
            command: intent.command,
            exit_code,
            failed,
            elapsed_ms,
        };
        out.intent(Intent::OpenShellOutput {
            buffer: Box::new(buffer),
            meta,
            status: status.into_owned(),
            focus: may_focus,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_pipe(
        &self,
        world: &mut World,
        trace_sink: &dyn EventSink,
        document: DocumentId,
        revision: strop_core::id::BufferRevision,
        start: usize,
        end: usize,
        original: Option<String>,
        outcome: Outcome<jobs::ProcessOutput>,
        out: &mut StepOut,
    ) {
        let Some(doc) = world.docs.get(document) else {
            rejected(trace_sink, "shell", "pipe document closed");
            return;
        };
        if doc.buf().revision() != revision {
            if world.current() == document {
                world.message = "pipe: text changed under the job — skipped".into();
            }
            rejected(trace_sink, "shell", "pipe revision changed");
            return;
        }
        if doc.buf().readonly {
            if world.current() == document {
                world.message = "pipe: readonly buffer".into();
            }
            rejected(trace_sink, "shell", "pipe readonly buffer");
            return;
        }
        let output = match outcome {
            Outcome::Success(output) => output.stdout,
            Outcome::Failed { failure, partial } => {
                if world.current() == document {
                    let detail = partial
                        .as_ref()
                        .map(|partial| partial.stderr.trim())
                        .filter(|stderr| !stderr.is_empty())
                        .unwrap_or(&failure.message);
                    world.message = format!("pipe failed: {detail}");
                }
                rejected(trace_sink, "shell", "pipe command failed");
                return;
            }
            Outcome::Cancelled(_) => return,
        };
        let Some(original) = original else {
            rejected(trace_sink, "shell", "pipe intent lost its captured text");
            return;
        };
        let buf = doc.buf();
        if end > buf.len_bytes()
            || !buf.is_boundary(start)
            || !buf.is_boundary(end)
            || buf.text().byte_slice(start..end) != original.as_str()
        {
            if world.current() == document {
                world.message = "pipe: text changed under the job — skipped".into();
            }
            rejected(trace_sink, "shell", "pipe range changed");
            return;
        }
        let replacement = if original.ends_with('\n') {
            output
        } else {
            output.strip_suffix('\n').unwrap_or(&output).to_owned()
        };
        out.intent(Intent::ApplyShellEdit {
            document,
            revision,
            edits: vec![strop_core::Replacement::new(
                strop_core::Range::charwise(start, end),
                replacement,
            )],
            land_at: start,
            flash_cursor: true,
            success_message: "piped".into(),
            error_prefix: "pipe",
            reject_label: "pipe replacement rejected",
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_read(
        &self,
        world: &mut World,
        trace_sink: &dyn EventSink,
        document: DocumentId,
        revision: strop_core::id::BufferRevision,
        at: usize,
        outcome: Outcome<jobs::ProcessOutput>,
        out: &mut StepOut,
    ) {
        let Some(doc) = world.docs.get(document) else {
            rejected(trace_sink, "shell", "read document closed");
            return;
        };
        if doc.buf().revision() != revision {
            if world.current() == document {
                world.message = ":r: text changed under the job — skipped".into();
            }
            rejected(trace_sink, "shell", "read revision changed");
            return;
        }
        let output = match outcome {
            Outcome::Success(output) => output.stdout,
            Outcome::Failed { failure, partial } => {
                if world.current() == document {
                    let detail = partial
                        .as_ref()
                        .map(|partial| partial.stderr.trim())
                        .filter(|stderr| !stderr.is_empty())
                        .unwrap_or(&failure.message);
                    world.message = format!(":r failed: {detail}");
                }
                rejected(trace_sink, "shell", "read command failed");
                return;
            }
            Outcome::Cancelled(_) => return,
        };
        let mut text = String::with_capacity(output.len() + 1);
        text.push('\n');
        text.push_str(output.trim_end_matches('\n'));
        let lines = output.lines().count();
        out.intent(Intent::ApplyShellEdit {
            document,
            revision,
            edits: vec![strop_core::Replacement::new(
                strop_core::Range::charwise(at, at),
                text,
            )],
            land_at: at + 1,
            flash_cursor: false,
            success_message: format!("read {lines} lines"),
            error_prefix: ":r",
            reject_label: "read insertion rejected",
        });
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
