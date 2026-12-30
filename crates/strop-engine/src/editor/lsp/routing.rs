//! Reply admission and presentation, guarded by request ownership.
use super::state::ReplyKey;
use super::workspace_symbols;
use crate::editor::{trace, Editor};
use strop_core::worker::{FailureKind, Outcome};
use strop_core::workspace::ResourceLocation;
use strop_lsp::{
    protocol::ResolvedDiag, Diag, DiagnosticContext, LocKind, LspEvent, ReplyContext, ServerEdit,
    ServerId, ServerLocation,
};

impl Editor {
    /// The one place a server's answer ends its request's ticket, before
    /// anyone decides whether the answer is still wanted.
    fn lsp_reply_arrived(&mut self, event: &LspEvent) {
        let (key, outcome) = match event {
            LspEvent::HoverText { context, .. }
            | LspEvent::GotoLocation { context, .. }
            | LspEvent::Locations { context, .. }
            | LspEvent::Edits { context, .. }
            | LspEvent::WorkspaceEdits { context, .. }
            | LspEvent::ActionList { context, .. }
            | LspEvent::Symbols { context, .. }
            | LspEvent::Note { context, .. } => (
                ReplyKey::Stamp(context.stamp.server, context.stamp.request),
                Outcome::Success(()),
            ),
            LspEvent::WorkspaceSymbols {
                server, generation, ..
            } => (
                ReplyKey::Workspace(*server, *generation),
                Outcome::Success(()),
            ),
            LspEvent::WorkspaceSymbolsFailed {
                server,
                generation,
                reason,
            } => (
                ReplyKey::Workspace(*server, *generation),
                Outcome::failed(FailureKind::Protocol, reason.clone()),
            ),
            LspEvent::Diagnostics { .. }
            | LspEvent::Ready { .. }
            | LspEvent::Failed { .. }
            | LspEvent::NotificationDropped { .. }
            | LspEvent::ServerMessage { .. }
            | LspEvent::ServerApplyEdit { .. } => return,
        };
        self.lsp_untrack(key, outcome);
    }

    pub(crate) fn handle_lsp_event(&mut self, event: LspEvent) {
        trace::services::lsp(&*self.scheduler.trace_sink, &event);
        self.lsp_reply_arrived(&event);
        match event {
            LspEvent::Ready { server, name } => server_ready(self, server, &name),
            LspEvent::Failed { server, name, hint } => server_failed(self, server, &name, &hint),
            LspEvent::NotificationDropped { server, name, .. } => server_said(
                self,
                server,
                format!(
                    "lsp: {name}: a notification too large to decode (over 512 MiB) was ignored"
                ),
                "dropped notice for an unowned server",
            ),
            LspEvent::ServerMessage { server, name, text } => server_said(
                self,
                server,
                format!("lsp: {name}: {text}"),
                "message for an unowned server",
            ),
            LspEvent::Diagnostics {
                context,
                doc,
                diags,
            } => publish_diagnostics(self, context, doc, diags),
            LspEvent::HoverText { context, text } => super::hover::prepare(self, context, text),
            LspEvent::Note { context, text } => show_note(self, context, text),
            LspEvent::Edits { context, edits } => apply_format_edits(self, context, edits),
            LspEvent::WorkspaceEdits { context, edits } => {
                apply_workspace_edits(self, context, edits)
            }
            LspEvent::ServerApplyEdit {
                server,
                request_id,
                encoding,
                label,
                edits,
            } => {
                crate::editor::excerpt::open_server_apply_edit(
                    self, server, request_id, encoding, label, edits,
                );
            }
            LspEvent::Symbols { context, symbols } => {
                crate::editor::symbols::build::server_reply(self, &context, Some(symbols), None);
            }
            LspEvent::WorkspaceSymbols {
                server,
                encoding,
                generation,
                symbols,
            } => workspace_symbols::reply(self, server, encoding, generation, symbols),
            LspEvent::WorkspaceSymbolsFailed {
                server,
                generation,
                reason,
            } => workspace_symbols::reply_failed(self, server, generation, reason),
            LspEvent::ActionList { context, actions } => {
                if reply_wanted(self, &context, "code-action owner/revision changed") {
                    self.deliver_code_actions(actions, context.encoding);
                }
            }
            LspEvent::GotoLocation { context, location } => {
                if reply_wanted(
                    self,
                    &context,
                    "navigation request/server/document/revision changed",
                ) {
                    self.jump_to_location(
                        location,
                        context,
                        crate::editor::io::OpenDestination::Current,
                    );
                }
            }
            LspEvent::Locations {
                context,
                kind,
                items,
                sources,
            } => show_locations(self, context, kind, items, sources),
        }
    }
}

/// Close the reply's request ownership; a refusal is traced and the
/// reply is not used.
fn reply_wanted(editor: &mut Editor, context: &ReplyContext, refusal: &str) -> bool {
    let wanted = editor.finish_lsp_reply(context);
    if !wanted {
        trace::services::rejected(&*editor.scheduler.trace_sink, "lsp", refusal);
    }
    wanted
}

fn server_ready(editor: &mut Editor, server: ServerId, name: &str) {
    let Some(index) = editor
        .lsp_state
        .servers
        .iter()
        .position(|owner| owner.id == server)
    else {
        trace::services::rejected(
            &*editor.scheduler.trace_sink,
            "lsp",
            "readiness for an unowned server",
        );
        return;
    };
    editor.clear_lsp_failure(server);
    editor.lsp_state.servers[index].ready = true;
    editor.lsp_initialized(server, &Outcome::Success(()));
    let capable = editor
        .calls()
        .observe_owned("lsp.document_symbol_capability", &server, || {
            editor.lsp_state.servers[index]
                .client
                .as_ref()
                .is_some_and(|c| c.caps().document_symbols())
        });
    if !matches!(capable, Ok(true)) {
        editor.analysis.symbols.incapable.insert(server);
    }
    // Success must not erase a configuration warning (0033 §2):
    // readiness is reported alongside it.
    editor.world.message = match editor.layer_warning() {
        Some(warning) => format!("lsp: {name} ready — {warning}"),
        None => format!("lsp: {name} ready"),
    };
    // A server that warmed up while the workspace symbols picker is open
    // joins it now (0063 §2).
    editor.query_workspace_symbols();
}

fn server_failed(editor: &mut Editor, server: ServerId, name: &str, hint: &str) {
    // Captured before teardown erases the bindings (0092 §2.4).
    let restart = editor.lsp_restart_plan(server);
    if !editor.record_lsp_failure(server, name, hint) {
        trace::services::rejected(
            &*editor.scheduler.trace_sink,
            "lsp",
            "failure for an unowned server",
        );
        return;
    }
    editor.lsp_failed(server);
    editor.world.message = match restart {
        Some(plan) => editor.lsp_restart(plan, name),
        None => format!("lsp: {name} failed — :explain for details"),
    };
}

/// A status-line notice counts only from a server the editor owns.
fn server_said(editor: &mut Editor, server: ServerId, message: String, unowned: &str) {
    if editor.lsp_state.servers.iter().any(|s| s.id == server) {
        editor.world.message = message;
    } else {
        trace::services::rejected(&*editor.scheduler.trace_sink, "lsp", unowned);
    }
}

fn publish_diagnostics(
    editor: &mut Editor,
    context: DiagnosticContext,
    doc: ResourceLocation,
    diags: Vec<Diag>,
) {
    let valid = editor
        .lsp_state
        .bindings
        .get(&context.document)
        .is_some_and(|b| {
            b.server == context.server
                && b.path == doc.path
                && b.target == doc.filesystem
                && b.revision == context.revision
        });
    let Some(doc_buffer) = editor
        .world
        .docs
        .get(context.document)
        .filter(|d| valid && d.buf().revision() == context.revision)
    else {
        trace::services::rejected(
            &*editor.scheduler.trace_sink,
            "lsp",
            "diagnostic owner/revision changed",
        );
        return;
    };
    let buffer = &doc_buffer.buf();
    let resolved: Vec<ResolvedDiag> = diags
        .into_iter()
        .map(|d| d.resolve(context.encoding, buffer))
        .collect();
    editor.record_diagnostics(
        context.document,
        crate::world::DocumentDiagnostics {
            revision: context.revision,
            items: resolved,
        },
    );
}

fn show_note(editor: &mut Editor, context: ReplyContext, text: String) {
    if context.kind == strop_lsp::RequestKind::DocumentSymbols {
        // an error or "no symbols": the build's owner words it
        crate::editor::symbols::build::server_reply(editor, &context, None, Some(text));
        return;
    }
    editor.continue_after_format(&context, Some(text.clone()));
    if reply_wanted(
        editor,
        &context,
        "navigation request/server/document/revision changed",
    ) {
        editor.world.message = text;
    }
}

fn apply_format_edits(editor: &mut Editor, context: ReplyContext, edits: Vec<ServerEdit>) {
    if !reply_wanted(editor, &context, "edit request owner/revision changed") {
        editor.continue_after_format(
            &context,
            Some("format reply was stale; source edits retained".into()),
        );
        return;
    }
    if edits.is_empty() {
        editor.world.message = "already formatted".into();
        editor.continue_after_format(&context, None);
        return;
    }
    let Some(location) = editor
        .lsp_state
        .bindings
        .get(&context.stamp.document)
        .map(|binding| ResourceLocation {
            filesystem: binding.target.clone(),
            path: binding.path.clone(),
        })
    else {
        trace::services::rejected(
            &*editor.scheduler.trace_sink,
            "lsp",
            "edits for an unbound document",
        );
        editor.continue_after_format(
            &context,
            Some("source binding was lost before formatting".into()),
        );
        return;
    };
    let plan = editor.build_change_plan(
        crate::editor::changes::ChangeProducer::Format,
        vec![(location, edits)],
        context.encoding,
    );
    let refused = !plan.refused.is_empty()
        || plan.documents.iter().any(|target| {
            editor
                .world
                .docs
                .get(target.document)
                .is_none_or(|document| document.buf().readonly)
        });
    editor.apply_change_plan(plan);
    editor.continue_after_format(&context, refused.then(|| editor.world.message.clone()));
}

fn apply_workspace_edits(
    editor: &mut Editor,
    context: ReplyContext,
    edits: Vec<(ResourceLocation, Vec<ServerEdit>)>,
) {
    if context.kind == strop_lsp::RequestKind::WillRenameFiles {
        // Rename-preparation replies resume the staged filesystem apply;
        // an empty set is a valid "this server contributes nothing"
        // answer, never an error.
        editor.will_rename_edits(context, edits);
        return;
    }
    if !reply_wanted(editor, &context, "workspace-edit owner/revision changed") {
        return;
    }
    if edits.is_empty() {
        editor.world.message = format!("lsp: {} made no edits", context.kind.label());
        return;
    }
    let producer = match context.kind {
        strop_lsp::RequestKind::Rename => crate::editor::changes::ChangeProducer::Rename,
        _ => crate::editor::changes::ChangeProducer::CodeAction,
    };
    let plan = editor.build_change_plan(producer, edits, context.encoding);
    editor.present_change_plan(plan);
}

/// One location is a jump; several open a list to choose from.
fn show_locations(
    editor: &mut Editor,
    context: ReplyContext,
    kind: LocKind,
    items: Vec<ServerLocation>,
    sources: Vec<String>,
) {
    if !reply_wanted(editor, &context, "location-list owner changed") {
        return;
    }
    match items.len() {
        0 => {
            editor.world.message = format!("no {}", kind.label());
        }
        1 => {
            if let Some(location) = items.into_iter().next() {
                editor.jump_to_location(
                    location,
                    context,
                    crate::editor::io::OpenDestination::Current,
                );
            }
        }
        count => {
            use strop_picker::Kind;
            let items = super::locations::rows(editor, items, sources);
            let mut glue = crate::editor::picker::PickerGlue::diagnostics(
                strop_picker::Picker::new(Kind::Locations, items, false),
            );
            glue.lsp_context = Some(context);
            editor.set_picker(glue);
            editor.world.message = format!("{count} {}", kind.label());
        }
    }
}
