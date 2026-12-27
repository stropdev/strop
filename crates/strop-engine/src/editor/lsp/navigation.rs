//! Namespace-preserving LSP jumps and source-context inheritance.
use super::{lsp_language, state};
use crate::editor::{
    io::{OpenDestination, OpenIntent},
    trace, Editor,
};
use strop_workspace::{Filesystem, ResourceLocation};

impl Editor {
    pub(crate) fn jump_to_location(
        &mut self,
        location: strop_lsp::ServerLocation,
        context: strop_lsp::ReplyContext,
        destination: OpenDestination,
    ) {
        if !self.lsp_context_fresh(&context) {
            return;
        }
        let intent = OpenIntent::LspLocation {
            context,
            position: location.position,
        };
        self.request_navigation_target(location.doc, intent, destination);
    }

    /// Navigate in the producer's namespace. Remote rows require a live
    /// endpoint seed; a picker must never reopen an analogous local file.
    pub(crate) fn request_navigation_target(
        &mut self,
        location: ResourceLocation,
        intent: OpenIntent,
        destination: OpenDestination,
    ) {
        match location.filesystem {
            Filesystem::Local if !location.path.is_absolute() => {
                self.message = strop_workspace::AddressError::RelativePath.to_string();
            }
            Filesystem::Local => self.request_target_in(
                crate::files::FileTarget::Local(location.path),
                intent,
                destination,
            ),
            Filesystem::Remote(endpoint) => {
                // The target is a file on the replying server's host:
                // resolve it through an open document's canonical seed
                // (`with_path` keeps endpoint + native bytes) — the
                // analogous local path is never opened or probed.
                match self.remote_file_for(&endpoint) {
                    Some(seed) => match seed.with_path(location.path) {
                        Ok(file) => self.request_target_in(
                            crate::files::FileTarget::Remote(file.into()),
                            intent,
                            destination,
                        ),
                        Err(error) => {
                            trace::services::rejected("lsp", "remote navigation target invalid");
                            self.message = format!("lsp: remote target invalid: {error}");
                        }
                    },
                    None => {
                        trace::services::rejected("lsp", "remote navigation endpoint lost");
                        self.message =
                            "lsp: the remote workspace for this target was closed".into();
                    }
                }
            }
        }
    }

    pub(crate) fn finish_lsp_jump(
        &mut self,
        target: strop_core::id::DocumentId,
        position: strop_lsp::ServerPosition,
        context: strop_lsp::ReplyContext,
        destination: OpenDestination,
    ) {
        if !self.lsp_context_fresh(&context) {
            trace::services::rejected("lsp", "navigation changed while target was loading");
            return;
        }
        let Some(target_doc) = self.docs.get(target) else {
            return;
        };
        let Some(binding) = self.lsp_state.bindings.get(&context.stamp.document) else {
            return;
        };
        let outside = match &target_doc.source {
            // A remote target is outside the workspace when its remote
            // path leaves the binding's remote root — never by
            // comparing against local paths.
            crate::editor::document::DocumentSource::Remote(file) => {
                !file.file.path().starts_with(&binding.root)
            }
            _ => target_doc
                .buf()
                .path
                .as_ref()
                .is_some_and(|path| !self.cwd.join(path).starts_with(&binding.root)),
        };
        let head = position
            .navigation_offset(target_doc.buf(), context.encoding)
            .get();
        self.begin_jump_in(destination);
        self.lsp_state.navigation = None;
        self.switch_to_target(target);
        if outside && !self.buf().readonly {
            self.set_readonly(strop_core::ReadonlyReason::OutsideWorkspace);
            self.message = "readonly — outside workspace (:set noro to edit)".into();
        }
        self.set_head(head);
        self.clamp_cursor();
        // definition/reference landings use the 0051 §7 placement:
        // center the target unless it is already comfortably visible
        self.place_jump_target();
        // A server-originated jump carries its language-service context
        // (0049 §4.1): the replying server keeps answering inside the
        // target. A live binding another navigation established is never
        // switched (0049 §4.5), and namespaces never cross (0049 §4.7).
        let origin = self
            .lsp_state
            .bindings
            .get(&context.stamp.document)
            .map(|b| {
                (
                    b.server,
                    b.root.clone(),
                    b.target.clone(),
                    b.language.clone(),
                )
            });
        if let Some((server, root, origin_target, language)) = origin {
            let target_bound = self.lsp_state.bindings.contains_key(&target);
            let doc = self.lsp_doc_path(target);
            // C and C++ headers are interchangeable for the server that
            // serves both (0049 §4.4: an ambiguous `.h` inherits).
            let language_compatible = doc
                .as_ref()
                .and_then(|doc| lsp_language(&doc.path))
                .is_none_or(|known| {
                    known == language
                        || (matches!(known, "c" | "cpp")
                            && matches!(language.as_str(), "c" | "cpp"))
                });
            let context_free = !self.lsp_state.jump_contexts.contains_key(&target);
            if let (false, true, Some(doc), true) =
                (target_bound, context_free, doc, language_compatible)
            {
                if doc.filesystem == origin_target {
                    // A routing hint, not open state: didOpen follows in
                    // lsp_maybe_attach and becomes the real binding.
                    self.lsp_state.jump_contexts.insert(
                        target,
                        state::JumpContext {
                            server,
                            root,
                            language,
                            target: origin_target,
                        },
                    );
                }
            }
        }
        self.scroll_to_cursor(self.view_rows());
        self.lsp_attach_document(self.current());
    }

    /// A server-owned location uses the reply's encoding. Diagnostics
    /// without a reply context already carry byte columns. Both keep the
    /// producer's namespace and require a live seed on a remote host.
    pub(crate) fn open_picker_location(
        &mut self,
        location: ResourceLocation,
        line: usize,
        col: usize,
        context: Option<strop_lsp::ReplyContext>,
        destination: OpenDestination,
    ) {
        let line = strop_core::id::LineIndex::new(line.saturating_sub(1));
        let col = col.saturating_sub(1);
        if let Some(context) = context {
            self.jump_to_location(
                strop_lsp::ServerLocation {
                    doc: location,
                    position: strop_lsp::ServerPosition {
                        line,
                        column: strop_lsp::ServerColumn::new(col),
                    },
                },
                context,
                destination,
            );
        } else {
            self.request_navigation_target(
                location,
                OpenIntent::Grep {
                    line,
                    column: strop_core::id::ByteColumn::new(col),
                },
                destination,
            );
        }
    }
}
