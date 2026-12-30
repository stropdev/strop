//! Where a published document lands, by what the open was for.
use super::{Editor, OpenDestination, OpenIntent};
use crate::editor::picker::walk::Visit;
use strop_core::id::DocumentId;

impl Editor {
    pub(super) fn finish_open(
        &mut self,
        document: DocumentId,
        intent: OpenIntent,
        destination: OpenDestination,
        visit: Option<Visit>,
    ) {
        self.resolve_indent_for(document);
        if !matches!(intent, OpenIntent::Jump(_)) {
            self.rebind_file_jumps(document);
        }
        match intent {
            OpenIntent::Jump(jump) => jump.finish(self, document, destination),
            OpenIntent::SearchHit(hit) => {
                let at = visit
                    .as_ref()
                    .and_then(|visit| visit.position(self.doc(document).buf().text(), &hit));
                let Some(at) = at else {
                    self.world.message = format!(
                        "{}: search hit changed; refresh Search before opening it",
                        self.doc(document).label(&self.world.cwd)
                    );
                    return;
                };
                self.begin_jump_in(destination);
                self.jump_land(document, at);
                self.discover_git();
                self.lsp_attach_document(self.current());
            }
            symbol @ OpenIntent::Symbol { .. } => {
                let Some(offset) = symbol_offset(self, document, &symbol) else {
                    self.world.message = "symbol target changed — reopen the list".into();
                    return;
                };
                self.begin_jump_in(destination);
                self.jump_land(document, offset);
                self.lsp_attach_document(document);
            }
            OpenIntent::LspLocation { context, position } => {
                let landed = match visit.as_ref().and_then(Visit::reference_step_root) {
                    Some(root) => {
                        self.land_server_location(document, position, context, destination, root)
                    }
                    None => self.finish_lsp_jump(document, position, context, destination),
                };
                if !landed {
                    return;
                }
            }
            OpenIntent::Split { vertical } => self.split_document(vertical, document),
            OpenIntent::Tab => super::super::tabs::open_document(self, document),
            // Background opens never move focus; a pending collection
            // build counts down and assembles when its sources land.
            OpenIntent::CollectionSource { owner } => self.collection_source_ready(owner),
            intent => show_document(self, document, intent, destination),
        }
        if let Some(visit) = visit {
            visit.set_walk_list(self);
        }
    }
}

/// Where a symbol row lands in the loaded text; `None` when the row no longer
/// describes this document.
fn symbol_offset(editor: &mut Editor, document: DocumentId, symbol: &OpenIntent) -> Option<usize> {
    let OpenIntent::Symbol {
        query,
        buffer,
        name,
        location,
        line,
        column,
    } = symbol
    else {
        return None;
    };
    let mut disk_verified = false;
    if let Some(query) = *query {
        disk_verified = list_evidence(editor, query)? && buffer.is_none();
    }
    let doc = editor.doc(document);
    if editor.lsp_document_location(document).as_ref() != Some(location)
        || buffer.is_some_and(|b| b != (document, doc.buf().revision()))
    {
        return None;
    }
    let source = *column;
    let (column, encoding) = match source {
        strop_picker::SymbolColumn::Byte(column) => (
            strop_lsp::ServerColumn::new(column.get()),
            strop_lsp::PositionEncoding::Utf8,
        ),
        strop_picker::SymbolColumn::Server {
            server,
            encoding,
            column,
        } => {
            if !editor
                .lsp_state
                .servers
                .iter()
                .any(|s| s.ready && s.id == server)
                || editor
                    .lsp_state
                    .bindings
                    .get(&document)
                    .is_some_and(|b| b.server != server)
                || (query.is_some()
                    && !editor.lsp_state.attach.attached.iter().any(|a| {
                        a.server == server
                            && a.target == location.filesystem
                            && location.path.starts_with(&a.root)
                    }))
            {
                return None;
            }
            (column, encoding)
        }
    };
    let text = doc.buf().text();
    let at = strop_lsp::ServerPosition {
        line: *line,
        column,
    };
    let offset = strop_lsp::checked_byte_offset(text, at, encoding)
        .ok()?
        .get();
    // Unversioned workspace/symbol ranges do not certify the
    // server saw the target bytes. Check the actual name, or
    // corroborate a qualified label with this server's exact
    // documentSymbol selection. Never search for a nearby token.
    if query.is_some() && !super::super::symbols::jump::token_at(text, offset, name) {
        let corroborated = match source {
            strop_picker::SymbolColumn::Byte(_) => disk_verified,
            strop_picker::SymbolColumn::Server { server, .. } => {
                super::super::symbols::jump::corroborates(
                    editor, document, server, at, offset, name,
                )
            }
        };
        if !corroborated {
            return None;
        }
    }
    Some(offset)
}

/// Take the listed symbol's evidence: `None` when its workspace or scan moved
/// on, else whether the disk bytes were witnessed.
fn list_evidence(editor: &mut Editor, query: u64) -> Option<bool> {
    let jump = editor
        .analysis
        .symbols
        .jump
        .take()
        .filter(|jump| jump.query == query);
    let evidence = editor
        .world
        .tape
        .observe_owned("symbols.navigation_evidence", &query, || {
            jump.map(|j| {
                let root_live = editor
                    .world
                    .workspaces
                    .resolve(&j.root)
                    .map(|(id, ctx)| (id, ctx.incarnation))
                    == j.workspace;
                let scan_live = if j.root.local_path().is_some() {
                    j.epoch
                        .is_some_and(|v| v.load(std::sync::atomic::Ordering::Acquire))
                } else {
                    j.workspace.is_some()
                };
                (root_live && scan_live, j.disk.is_some())
            })
        });
    match evidence {
        Ok(Some((true, disk))) => Some(disk),
        _ => None,
    }
}

/// A plain open: focus the document and place the caret the intent asked for.
fn show_document(
    editor: &mut Editor,
    document: DocumentId,
    intent: OpenIntent,
    destination: OpenDestination,
) {
    if destination != OpenDestination::Current || matches!(intent, OpenIntent::Grep { .. }) {
        editor.begin_jump_in(destination);
    }
    if matches!(intent, OpenIntent::AtLine { .. } | OpenIntent::Grep { .. }) {
        editor.switch_to_target(document);
    } else {
        editor.switch_to(document);
    }
    if editor.doc(document).directory_metadata_ref().is_some()
        && !editor.doc(document).buf().is_dirty()
    {
        editor.restore_directory_view(document);
    }
    if matches!(
        intent,
        OpenIntent::Switch { readonly: true } | OpenIntent::AtLine { readonly: true, .. }
    ) {
        editor.set_readonly(strop_core::ReadonlyReason::Command);
    }
    place_caret(editor, intent);
    editor.remember_directory_view();
    editor.remember_remote_destination();
    editor.discover_git();
    editor.lsp_attach_document(editor.current());
    editor.recovery_offer_for(document);
}

fn place_caret(editor: &mut Editor, intent: OpenIntent) {
    match intent {
        OpenIntent::DirectoryParent { child } => {
            if let Some(line) = editor
                .directory()
                .and_then(|directory| directory.line_for(&child))
            {
                editor.set_head(editor.buf().line_start(line));
                editor.place_jump_target();
            }
        }
        OpenIntent::AtLine { line, .. } => {
            editor.set_head(
                editor
                    .buf()
                    .line_start(line.get().min(editor.buf().last_content_line())),
            );
            editor.run_motion("^");
        }
        OpenIntent::Grep { line, column } => {
            let line = line.get().min(editor.buf().last_content_line());
            let offset = editor
                .buf()
                .line_start(line)
                .saturating_add(column.get())
                .min(editor.buf().line_end(line));
            editor.set_head(editor.buf().clamp_boundary(offset));
            // grep/symbol landings use the 0051 §7
            // placement: center unless comfortably visible
            editor.place_jump_target();
        }
        _ => {}
    }
}
