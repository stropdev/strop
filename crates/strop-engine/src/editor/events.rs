//! The unified event source (0018 §services): every async producer —
//! terminal, LSP, git, shell, picker, clipboard — lands on ONE channel
//! as a typed `Event`. The main loop parks on it; workers wake the
//! loop the instant they post. Gone: the 500ms poll latency between a
//! job finishing and the UI noticing.
//!
//! The transport itself is bounded (0056 AR06): wake hints coalesce,
//! semantic events are admitted under count/byte bounds with visible
//! refusal, and native readers backpressure off the UI thread. Fairness
//! (EVENTS_PER_TURN/TURN_BUDGET) stays a scheduling property, not a
//! substitute for a retention bound.
//!
//! Forwarder threads move each job channel into the app channel. The
//! headless harness keeps the raw channels (no forwarders) and drives
//! the same per-event handlers through the drains.

use std::sync::mpsc::Receiver;
mod channel;
pub use channel::{
    channel, AdmissionRefusal, EventReceiver, EventSender, RecvTimeoutError, Refused,
    RequestSender, StdinSink, TryRecvError, EVENTS_PER_TURN, MAX_QUEUED_PASTE_BYTES,
    MAX_SEMANTIC_EVENTS, TURN_BUDGET,
};

/// Shutdown and headless jobs barriers also observe physical source
/// threads. Their final `is_finished` transition has no corresponding
/// app event: after consuming the last result, recheck quiescence at
/// this bounded interval instead of parking until the entire deadline.
/// This is not used on the input→render path.
pub const QUIESCENCE_POLL: std::time::Duration = std::time::Duration::from_millis(16);

use super::Editor;

mod types;
pub use types::{Completion, Event, Notice, Request};

/// A forwarder: move every item of a job channel onto the app channel.
/// Job-channel events are one-shot facts (completions, terminal stops),
/// never coalescible UI hints: a full semantic lane must backpressure the
/// forwarder, never drop the event. A refused-then-dropped terminal event
/// strands the editor's pending state (0057 VF19, the UiSessionModel
/// storm finding: a storm-full lane refused the forwarded picker-ranking
/// `Stopped`, the forwarder died, `picker_ranking.retiring` never emptied
/// and shutdown burned its whole jobs budget).
fn forward<T: Send + 'static>(
    rx: Receiver<T>,
    tx: EventSender,
    wrap: impl Fn(T) -> Completion + Send + 'static,
) {
    std::thread::spawn(move || {
        while let Ok(item) = rx.recv() {
            let event = wrap(item);
            if tx.send_blocking(event).is_err() {
                break;
            }
        }
    });
}

impl Editor {
    /// Connect the editor's job channels to the app event channel
    /// (TUI only — headless keeps the raw channels for its drains).
    /// Late-attaching LSP servers forward through the retained sender.
    pub fn connect_events(&mut self, tx: EventSender) {
        if let Some(rx) = self.terminals.rx.take() {
            forward(rx, tx.clone(), Completion::TerminalUpdate);
        }
        if let Some(rx) = self.io.rx.take() {
            forward(rx, tx.clone(), Completion::Io);
        }
        if let Some(rx) = self.remote_completion.rx.take() {
            forward(rx, tx.clone(), |event| {
                Completion::RemoteCompletion(Box::new(event))
            });
        }
        if let Some(rx) = self.shell_rx.take() {
            forward(rx, tx.clone(), Completion::Shell);
        }
        if let Some(rx) = self.git_rx.take() {
            forward(rx, tx.clone(), |job| Completion::Git(Box::new(job)));
        }
        if let Some(rx) = self.clipboard.rx.take() {
            forward(rx, tx.clone(), Completion::Clipboard);
        }
        if let Some(rx) = self.preview_rx.take() {
            forward(rx, tx.clone(), Completion::Preview);
        }
        if let Some(rx) = self.picker_ranking.rx.take() {
            forward(rx, tx.clone(), Completion::PickerRanking);
        }
        if let Some(rx) = self.analysis.rx.take() {
            forward(rx, tx.clone(), Completion::Analysis);
        }
        if let Some(rx) = self.resolution.rx.take() {
            forward(rx, tx.clone(), Completion::Resolution);
        }
        self.connect_picker_stream(&tx);
        for srv in &mut self.lsp_servers {
            let rx = std::mem::replace(&mut srv.rx, std::sync::mpsc::channel().1);
            forward(rx, tx.clone(), Completion::Lsp);
        }
        let rx = self.lsp_state.attach.take_rx();
        forward(rx, tx.clone(), |record| {
            Completion::LspAttach(Box::new(record))
        });
        self.completion.connect_events(tx.clone());
        self.app_tx = Some(tx);
        // 0058 S7: the local scope subscription starts with the event
        // loop, never at construction (pure seeding) — readiness is the
        // subscribe settle on the notify queue.
        self.start_notifications();
    }

    /// The handle the `strop -` reader delivers stdin through. It needs
    /// `connect_events` to have run.
    pub fn stdin_sink(&self) -> Option<StdinSink> {
        self.app_tx.clone().map(StdinSink)
    }

    /// A quit may remove the last pane before the drivers have drained the
    /// channel. At EOF a headless script can also finish with a pane intact.
    /// In either case owned jobs still settle, but the view takes no new work.
    pub(super) fn view_is_live(&self) -> bool {
        !self.should_quit && !self.finishing
    }

    /// Route one event to its handler (the per-event halves of the old
    /// drain loops; the drains call these in a try_recv loop).
    pub fn handle_app_event(&mut self, event: impl Into<Event>) {
        match event.into() {
            Event::Request(request) => self.handle_request(request),
            Event::Completion(completion) => self.handle_completion_event(completion),
        }
    }

    fn handle_request(&mut self, request: Request) {
        if !self.view_is_live() && request.needs_live_view() {
            return;
        }
        match request {
            Request::Input(input) => {
                self.handle_frontend_input(input);
                // a key, a paste or text has run the completion step itself
                self.after_event(true);
            }
            Request::Focus(focused) => {
                self.terminal_focus_changed(focused);
                if focused {
                    // git may have run in another window meanwhile
                    self.refresh_status_buffers();
                }
                self.after_event(false);
            }
            Request::Resize { .. } => self.after_event(false), // the loop redraws after every event
            Request::Notice(notice) => {
                self.set_message(notice.message().to_owned());
                self.after_event(false);
            }
            Request::Quit => {
                self.should_quit = true;
                self.after_event(false);
            }
        }
    }

    /// A key the editor's own normalizer produced from an `Input::Key`.
    pub(super) fn handle_editor_key(&mut self, key: strop_core::frontend_input::Key) {
        if !self.view_is_live() {
            return;
        }
        self.feed(key);
        self.after_event(true);
    }

    /// A paste, after the frontend's line-break normalization.
    pub(super) fn handle_paste(&mut self, text: String) {
        if !self.view_is_live() {
            return;
        }
        let bytes = text.len();
        let excerpt = strop_trace::capture_content().then(|| strop_trace::excerpt(&text));
        strop_trace::record_with(strop_trace::EventKind::Paste, || match &excerpt {
            Some((text, truncated)) => serde_json::json!({
                "bytes": bytes, "text": text, "truncated": truncated,
            }),
            None => serde_json::json!({"bytes": bytes}),
        });
        if self.resolution.blocked()
            || self.completion.defers_input()
            || !self.resolution.queue.is_empty()
        {
            self.resolution
                .queue
                .push_back(super::resolution::DeferredInput::Paste(text));
            return;
        }
        self.paste_bracketed(&text);
        self.after_event(false);
    }

    fn handle_completion_event(&mut self, completion: Completion) {
        if !self.view_is_live() && completion.needs_live_view() {
            return;
        }
        let completion_handled = matches!(
            &completion,
            Completion::CompletionWake | Completion::ResumeInput
        );
        match completion {
            Completion::TerminalUpdate(session) => self.handle_terminal_update(session),
            Completion::Notify => self.handle_notify(),
            Completion::CompletionWake => self.handle_completion(),
            Completion::Lsp(event) => {
                let readiness = matches!(
                    &event,
                    strop_lsp::LspEvent::Ready { .. } | strop_lsp::LspEvent::Failed { .. }
                );
                self.handle_lsp_event(event);
                if readiness {
                    self.completion_language_changed();
                }
            }
            Completion::LspAttach(record) => {
                self.handle_lsp_attach(*record);
                self.completion_language_changed();
            }
            Completion::Shell(r) => self.handle_shell_result(r),
            Completion::Stdin(chunk) => self.handle_stdin(chunk),
            Completion::Io(event) => self.handle_io(event),
            Completion::RemoteCompletion(event) => self.handle_remote_completion(*event),
            Completion::Git(job) => self.handle_git_job(*job),
            Completion::Picker(event) => self.handle_picker_event(event),
            Completion::PickerRanking(event) => self.handle_picker_ranking(event),
            Completion::Analysis(event) => self.handle_analysis(event),
            Completion::Resolution(event) => self.handle_resolution(event),
            Completion::ResumeInput => self.resume_deferred_input(),
            Completion::Preview(result) => self.handle_preview(result),
            Completion::Clipboard(content) => self.handle_clipboard(content),
        }
        self.after_event(completion_handled);
    }

    /// What every event ends with.
    fn after_event(&mut self, completion_handled: bool) {
        if self.view_is_live() {
            if !completion_handled {
                self.completion_after_action();
            }
            self.schedule_deferred_input();
        }
        // Coalesced draft checkpointing (0056 AR04): cheap staleness check
        // after every event; captures only what actually moved.
        self.recovery_after_event();
        self.surface_event_refusals();
    }

    /// A refused admission is visible (0056 AR06): the bounded lane
    /// records every refusal and the loop reports it rather than
    /// pretending the event landed.
    fn surface_event_refusals(&mut self) {
        let Some(tx) = &self.app_tx else { return };
        let refusals = tx.take_refusals();
        if refusals.is_empty() {
            return;
        }
        let mut classes: std::collections::BTreeMap<&'static str, usize> =
            std::collections::BTreeMap::new();
        for refusal in &refusals {
            *classes.entry(refusal.class).or_insert(0) += 1;
        }
        let summary = classes
            .iter()
            .map(|(class, count)| format!("{count}×{class}"))
            .collect::<Vec<_>>()
            .join(", ");
        self.message = format!("event queue full — refused: {summary}");
    }
    /// Outstanding finite work, independent of whether channels are
    /// forwarded (0056 AR06): start/handshake, mutation, checkpoint and
    /// stopping steps — never the liveness of a long-lived service. A
    /// running terminal session or a ready language server is NOT
    /// pending; a terminal in Starting/Closing or a server in
    /// start/handshake is, until it reaches its terminal outcome. Once
    /// `finishing` is set, LSP start/readiness stops counting: shutdown
    /// quiesces and closes services rather than waiting on them.
    /// Whether the analysis worker (syntax, indent guides, search highlights) owes a result for
    /// what the view shows. A headless `frame` waits for it, so its picture is the one a live
    /// session reaches once settled (#621).
    pub fn analysis_owed(&self) -> bool {
        self.analysis.pending()
    }

    /// The picker is still ranking or streaming rows: a frame drawn now shows a count such as
    /// `0 of 7…` that the next one will not. A script that wants the frame a person would
    /// see settles on this first (the conformance suite's oracle, #621's sibling).
    pub fn picker_settling(&self) -> bool {
        self.picker
            .as_ref()
            .is_some_and(|glue| glue.picker.streaming || glue.rank_pending.is_some())
            || !self.picker_ranking.retiring.is_empty()
            || self
                .picker_source
                .as_ref()
                .is_some_and(strop_picker::SourceWorker::busy)
    }
    pub fn async_pending(&self) -> bool {
        use strop_core::worker::Load;
        self.io_pending()
            || self.terminals.pending()
            || !self.shell_requests.is_empty()
            || self.clipboard.pending.is_some()
            || self.picker.as_ref().is_some_and(|glue| {
                glue.picker.streaming
                    || glue.rank_pending.is_some()
                    || (!self.finishing
                        && glue.wsources.iter().any(|(id, (_, pending))| {
                            *pending && self.lsp_servers.iter().any(|s| s.id == *id && s.ready)
                        }))
            })
            || !self.picker_ranking.retiring.is_empty()
            || self
                .picker_source
                .as_ref()
                .is_some_and(strop_picker::SourceWorker::busy)
            || self.analysis.pending()
            || self.completion.pending()
            || self.resolution.pending()
            || self
                .preview_loads
                .values()
                .any(|load| matches!(load, Load::Running(_)))
            || matches!(self.git_discovery, Load::Running(_))
            || matches!(self.hunk_load, Load::Running(_))
            || !self.log_requests.is_empty()
            || !self.dive_requests.is_empty()
            || self.card_request.is_some()
            || self.git_work.pending()
            || self
                .blame_gutters
                .values()
                .any(|gutter| gutter.request.is_some())
            || !self.lsp_state.attach.pending.is_empty()
            || self.remote_completion.pending.is_some()
            || (!self.finishing
                && (self.lsp_state.hover.is_some()
                    || self.lsp_state.navigation.is_some()
                    || self.lsp_servers.iter().any(|server| !server.ready)))
    }

    /// Finish is an explicit action in both modes. Preserve accepted writes;
    /// cancel observational work so shutdown cannot depend on a slow reader.
    pub(crate) fn finish_background_work(&mut self) {
        self.finishing = true;
        self.lsp_state.attach.enabled = false;
        self.stop_all_terminals();
        self.stop_remote_work();
        self.close_picker();
        // The watcher thread stops with the session.
        self.notify.stop();
        if let Some(source) = self.picker_source.as_ref() {
            source.close();
        }
        self.cancel_review_preparation();
        self.analysis.stop();
        self.stop_completion();
        self.resolution.stop();
        self.git_work.mutations.clear();
        self.request_session_save();
        self.recovery_on_finish();
        let cancel: Vec<_> = self
            .scheduler
            .handles
            .keys()
            .copied()
            .filter(|id| !self.io_write_pending(*id))
            .collect();
        for request in cancel {
            if let Some(handle) = self.scheduler.handles.remove(&request) {
                handle.cancel(strop_core::worker::CancelReason::Shutdown);
            }
        }
    }

    /// Report admitted effects that did not reach a confirmed shutdown outcome.
    pub fn take_shutdown_error(&mut self) -> Option<String> {
        let mut errors: Vec<String> = [
            self.io.session_error.take(),
            self.filesystem_shutdown_error(),
            self.recovery.last_error.take(),
        ]
        .into_iter()
        .flatten()
        .collect();
        match errors.len() {
            0 => None,
            1 => errors.pop(),
            _ => Some(errors.join("\n")),
        }
    }
}

#[cfg(test)]
#[path = "events/tests.rs"]
mod tests;
