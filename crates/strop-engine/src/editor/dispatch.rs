//! One typed input owner, computed from state (0028 P2): the replacement
//! for a hand-ordered condition chain whose branch positions were
//! load-bearing and invisible. Each owner declares its modal policy as
//! data; transient overlays forward keys in insert mode after dismissing
//! themselves (the 0.20.1 swallowed-keystroke fix), modal owners consume.

use super::{Editor, Mode};
use crate::world::InputOwner;
use strop_core::frontend_input::Key;

impl Editor {
    /// The typed owner of the next key, computed from state.
    pub(crate) fn input_owner(&self) -> InputOwner {
        if self.cmdline.is_open() {
            return InputOwner::Cmdline;
        }
        if super::ex::confirm_active(self) {
            return InputOwner::SubstituteConfirm;
        }
        if self.picker_open() {
            return InputOwner::Picker;
        }
        if self.files.recovery.offer.is_some() {
            return InputOwner::RecoveryOffer;
        }
        if self.lsp_state.hover_card.is_some() {
            return InputOwner::HoverCard;
        }
        if self.git.work.hunk_card.is_some() {
            return InputOwner::HunkCard;
        }
        if self.git.blame_card.is_some() || self.git.card_request.is_some() {
            return InputOwner::BlameCard;
        }
        // The undo browser owns keys only while its buffer is live and
        // current (the stale-state guard stays in feed_undo_browser).
        if self.editing.places.undo_browser.as_ref().is_some_and(|ub| {
            self.world
                .docs
                .get(ub.browser)
                .is_some_and(|d| d.buf().name.as_deref() == Some("undo tree"))
        }) {
            return InputOwner::UndoBrowser;
        }
        InputOwner::Document
    }

    /// Dispatch one key to its owner. Modal policy is the owner's data:
    /// transient overlays forward in insert mode; everything else
    /// consumes. The document owner is the mode machine.
    pub(super) fn dispatch_owned(&mut self, key: Key) {
        let owner = self.input_owner();
        if self.world.mode == Mode::Insert && owner.forwards_in_insert() {
            self.dismiss_overlay(owner);
            self.feed_document(key);
            return;
        }
        match owner {
            InputOwner::Cmdline => self.feed_cmdline(key),
            InputOwner::SubstituteConfirm => super::ex::feed_confirm(self, key),
            InputOwner::HoverCard => {
                if key == Key::Enter {
                    self.open_hover_document();
                } else {
                    self.lsp_state.hover_card = None;
                }
            }
            InputOwner::HunkCard => super::git::feed_hunk_card(self, key),
            InputOwner::BlameCard => {
                // Only a visible card consumes the key.
                if let Some(card) = self.dismiss_card_authority() {
                    if key == Key::Enter {
                        let commit = (!card.is_uncommitted()).then_some(card.sha);
                        self.navigate_blame(commit);
                    }
                } else {
                    // only an in-flight request was cancelled above; the
                    // key still belongs to whatever owns it next
                    self.dispatch_owned(key);
                }
            }
            InputOwner::Picker => self.feed_picker(key),
            InputOwner::RecoveryOffer => self.feed_recovery_offer(key),
            InputOwner::UndoBrowser => {
                if !self.feed_undo_browser(key) {
                    self.feed_document(key);
                }
            }
            InputOwner::Document => {
                if !super::cmdline::window::key(self, key) {
                    self.feed_document(key);
                }
            }
        }
    }

    /// Dismiss a transient overlay without consuming the key (insert-mode
    /// forwarding path).
    fn dismiss_overlay(&mut self, owner: InputOwner) {
        match owner {
            InputOwner::HoverCard => self.lsp_state.hover_card = None,
            InputOwner::HunkCard => self.close_hunk_card(),
            InputOwner::BlameCard => {
                let _ = self.dismiss_card_authority();
            }
            _ => {}
        }
    }

    /// The mode machine: insert/visual/normal dispatch.
    pub(crate) fn feed_document(&mut self, key: Key) {
        if super::user_keys::intercept(self, key) {
            return;
        }
        match self.world.mode {
            Mode::Insert => self.feed_insert(key),
            Mode::Visual | Mode::VisualLine | Mode::VisualBlock => self.feed_visual(key),
            Mode::Normal => self.feed_normal(key),
        }
    }

    /// Execute scheduler effects and drain cross-feature intents emitted by
    /// a feature reducer step in bounded FIFO order (RFC D3).
    pub(crate) fn drain_step_out(&mut self, mut out: crate::reducers::StepOut) {
        use crate::reducers::{Intent, ReducerEffect, MAX_INTENT_DEPTH};
        for effect in out.effects.drain(..) {
            match effect {
                ReducerEffect::LaunchShell {
                    ticket,
                    intent,
                    input,
                } => self.launch_shell_effect(ticket, intent, input),
                ReducerEffect::CancelTicket { request, reason } => {
                    self.scheduler.cancel(request, reason);
                }
            }
        }
        let mut depth = 0usize;
        while let Some(intent) = out.intents.pop_front() {
            depth += 1;
            debug_assert!(depth <= MAX_INTENT_DEPTH, "reducer intent cycle detected");
            if depth > MAX_INTENT_DEPTH {
                break;
            }
            match intent {
                Intent::OpenUserPath { path, intent } => self.request_user_open(&path, intent),
                Intent::RefuseReadonly => self.refuse_readonly(),
                Intent::OpenShellOutput {
                    buffer,
                    meta,
                    status,
                    focus,
                } => open_shell_output(self, *buffer, meta, &status, focus),
                Intent::ApplyShellEdit {
                    document,
                    revision,
                    edits,
                    land_at,
                    flash_cursor,
                    success_message,
                    error_prefix,
                    reject_label,
                } => {
                    if let Err(error) = self.apply(document, revision, edits, false) {
                        if self.current() == document {
                            self.world.message = format!("{error_prefix}: {error}");
                        }
                        crate::world::trace::rejected(
                            &*self.scheduler.trace_sink,
                            "shell",
                            reject_label,
                        );
                        continue;
                    }
                    if document == self.current() {
                        self.set_head(self.buf().clamp_boundary(land_at));
                        self.clamp_cursor();
                        if flash_cursor {
                            self.flash(strop_core::Range::charwise(self.head(), self.head()));
                        }
                        self.world.message = success_message;
                    }
                }
            }
        }
    }

    fn launch_shell_effect(
        &mut self,
        issued: crate::effect::Ticket,
        intent: crate::reducers::shell::ShellIntent,
        input: Option<String>,
    ) {
        use crate::reducers::shell::{process, ShellKey, ShellResult};
        use strop_core::worker::{CancelReason, Outcome};
        let command = intent.command.clone();
        let cwd = intent.cwd.clone();
        let ticket = intent.ticket.clone();
        let operation = match ticket.key {
            ShellKey::Display { .. } => "shell.display",
            ShellKey::Pipe { .. } => "shell.pipe",
            ShellKey::Read { .. } => "shell.read",
        };
        let tx = self.scheduler.engine_sender();
        let process_port = self.process_port();
        let ctl_socket = self.world.ctl_socket.clone();
        let job =
            crate::effect::EngineJob::spawning(operation, &intent, move |runtime, failure| {
                if let Some(failure) = failure {
                    strop_core::shutdown::ShutdownSender::deliver(
                        &tx,
                        super::events::EngineEvent::Shell(Box::new(ShellResult {
                            ticket,
                            outcome: Outcome::failed(failure.kind, failure.message),
                        })),
                    );
                    return None;
                }
                Some(strop_core::worker::spawn_with(
                    runtime,
                    "strop-shell",
                    move |outcome| {
                        strop_core::shutdown::ShutdownSender::deliver(
                            &tx,
                            super::events::EngineEvent::Shell(Box::new(ShellResult {
                                ticket,
                                outcome,
                            })),
                        );
                    },
                    move |token| {
                        if token.is_cancelled() {
                            return Outcome::Cancelled(CancelReason::OwnerClosed);
                        }
                        process::run_shell(
                            &*process_port,
                            &command,
                            &cwd,
                            ctl_socket.as_deref(),
                            input,
                            &token,
                        )
                    },
                ))
            })
            .key_only();
        let effect = crate::effect::Effect::Launch {
            ticket: issued,
            job: crate::effect::Job::Engine(job),
        };
        self.scheduler.launch(effect, &self.world.tape);
    }

    pub(crate) fn shell_run(&mut self, cmd: &str) {
        let mut out = crate::reducers::StepOut::default();
        let policy = self.effect_policy();
        let sink = self.scheduler.trace_sink.clone();
        let scheduler = &mut self.scheduler;
        self.shell.run(
            &mut self.world,
            &*sink,
            policy,
            cmd,
            || scheduler.issue(crate::effect::Scope::Session, crate::effect::Class::Read),
            &mut out,
        );
        self.drain_step_out(out);
    }

    pub(crate) fn pipe_run(&mut self, start: usize, end: usize, cmd: &str) {
        let mut out = crate::reducers::StepOut::default();
        let policy = self.effect_policy();
        let sink = self.scheduler.trace_sink.clone();
        let scheduler = &mut self.scheduler;
        self.shell.pipe_run(
            &mut self.world,
            &*sink,
            policy,
            start,
            end,
            cmd,
            || scheduler.issue(crate::effect::Scope::Session, crate::effect::Class::Read),
            &mut out,
        );
        self.drain_step_out(out);
    }

    pub(crate) fn read_command(&mut self, arg: &str) {
        let mut out = crate::reducers::StepOut::default();
        let policy = self.effect_policy();
        let sink = self.scheduler.trace_sink.clone();
        let scheduler = &mut self.scheduler;
        self.shell.read_command(
            &mut self.world,
            &*sink,
            policy,
            arg,
            || scheduler.issue(crate::effect::Scope::Session, crate::effect::Class::Read),
            &mut out,
        );
        self.drain_step_out(out);
    }

    pub(crate) fn revoke_shell_focus(&mut self) {
        self.shell.revoke_focus();
    }

    pub(crate) fn shell_output_meta(
        &self,
        doc: strop_core::id::DocumentId,
    ) -> Option<&crate::reducers::shell::ShellOutputMeta> {
        self.shell.output_meta(doc)
    }

    pub(crate) fn current_shell_output(&self) -> Option<&crate::reducers::shell::ShellOutputMeta> {
        self.shell.current_output(&self.world)
    }

    pub(crate) fn rerun_shell_output(&mut self) {
        let mut out = crate::reducers::StepOut::default();
        let policy = self.effect_policy();
        let sink = self.scheduler.trace_sink.clone();
        let scheduler = &mut self.scheduler;
        self.shell.rerun_output(
            &mut self.world,
            &*sink,
            policy,
            || scheduler.issue(crate::effect::Scope::Session, crate::effect::Class::Read),
            &mut out,
        );
        self.drain_step_out(out);
    }

    pub(crate) fn jump_shell_target(&mut self) -> bool {
        let mut out = crate::reducers::StepOut::default();
        let handled = self.shell.jump_target(&mut self.world, &mut out);
        self.drain_step_out(out);
        handled
    }

    pub(crate) fn shell_document_closed(&mut self, document: strop_core::id::DocumentId) {
        let mut out = crate::reducers::StepOut::default();
        self.shell.document_closed(document, &mut out);
        self.drain_step_out(out);
    }

    pub(crate) fn handle_shell_result(&mut self, result: crate::reducers::shell::ShellResult) {
        super::trace::services::shell(&*self.scheduler.trace_sink, &result);
        if !self.end_engine_ticket(result.ticket.request, &result.outcome) {
            return;
        }
        let mut out = crate::reducers::StepOut::default();
        let sink = self.scheduler.trace_sink.clone();
        self.shell
            .handle_result(&mut self.world, &*sink, result, &mut out);
        self.drain_step_out(out);
    }

    pub(crate) fn theme_command(&mut self, arg: &str) {
        if let Some(picker) = self.view.theme_command(&mut self.world, arg) {
            self.set_picker(super::picker::PickerGlue::diagnostics(picker));
        }
    }

    pub(crate) fn apply_theme(&mut self, id: strop_core::theme::ThemeId) {
        self.view.apply_theme(&mut self.world, id);
    }

    pub(crate) fn recording(&self) -> Option<char> {
        self.editing
            .repeat
            .recording
            .as_ref()
            .map(|recording| recording.register)
    }

    pub(crate) fn macro_toggle(&mut self, reg: char) {
        crate::reducers::editing::macros::start_recording(
            &mut self.world,
            &mut self.editing.repeat.recording,
            reg,
        );
    }

    pub(crate) fn macro_stop(&mut self) {
        crate::reducers::editing::macros::stop_recording(
            &mut self.world,
            &mut self.editing.repeat.recording,
            &mut self.editing.repeat.macros,
            &mut self.editing.repeat.registers,
        );
    }

    pub(crate) fn macro_play(&mut self, reg: char, count: usize) {
        let keys = crate::reducers::editing::macros::resolve_keys(
            &self.editing.repeat.macros,
            reg,
            || self.register(Some(reg)).text,
        );
        if keys.is_empty() {
            self.world.message = format!("register @{reg} is empty");
            return;
        }
        self.editing.repeat.last_macro = Some(reg);
        let depth = self.editing.repeat.macro_depth;
        if depth >= 64 {
            self.world.message = "macro recursion too deep".into();
            return;
        }
        if self.analysis.resolution.enabled {
            self.queue_macro(keys, count, depth + 1);
            return;
        }
        for _ in 0..count {
            for key in &keys {
                if self.world.should_quit {
                    return;
                }
                self.editing.repeat.macro_depth = depth + 1;
                self.feed(*key);
                self.editing.repeat.macro_depth = depth;
            }
        }
    }

    pub(crate) fn macro_again(&mut self, count: usize) {
        match self.editing.repeat.last_macro {
            Some(reg) => self.macro_play(reg, count),
            None => self.world.message = "no macro replayed yet".into(),
        }
    }
}

/// A command's output as its own document, focused or filed behind.
fn open_shell_output(
    editor: &mut Editor,
    buffer: strop_core::Buffer,
    meta: crate::reducers::shell::ShellOutputMeta,
    status: &str,
    focus: bool,
) {
    let doc_id = if focus {
        editor.open_temporary_output(buffer)
    } else {
        match editor.insert_document(super::Document::output(buffer)) {
            Ok(doc) => {
                editor.world.mru.push(doc);
                Some(doc)
            }
            Err(_) => {
                editor.world.message = "document identity space exhausted".into();
                None
            }
        }
    };
    if let Some(doc_id) = doc_id {
        editor.shell.outputs.insert(doc_id, meta);
    }
    editor.world.generation += 1;
    if focus {
        editor.world.message = format!("sh: {status} — q closes");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_core::Buffer;

    #[test]
    fn late_cards_cannot_consume_modal_field_input() {
        let mut editor = Editor::new(Buffer::from_text("x\n"));
        editor.open_remote_address();
        editor
            .fixture_set_hover_card(Some("late docs".into()))
            .unwrap();
        editor.feed_text("host");
        assert_eq!(
            editor
                .picker
                .active
                .as_ref()
                .unwrap()
                .picker
                .inputs
                .search
                .text(),
            "host"
        );
    }

    #[test]
    fn overlays_forward_in_insert_and_consume_in_normal() {
        let mut e = Editor::new(Buffer::from_text("x\n"));
        e.feed_text("i");
        e.fixture_set_hover_card(Some("late docs".into())).unwrap();
        e.feed(strop_core::frontend_input::Key::Esc);
        assert_eq!(e.world.mode, Mode::Normal, "esc landed through the overlay");
        assert!(e.lsp_state.hover_card.is_none());
        e.fixture_set_hover_card(Some("docs".into())).unwrap();
        e.feed(strop_core::frontend_input::Key::Char('j'));
        assert!(
            e.lsp_state.hover_card.is_none(),
            "normal mode: the key dismisses"
        );
    }
}
