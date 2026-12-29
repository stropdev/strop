//! Namespace-preserving LSP jumps and source-context inheritance.
use super::{lsp_language, state};
use crate::editor::{
    io::{OpenDestination, OpenIntent},
    trace, Editor,
};
use crate::files::FileTarget;
use strop_core::workspace::{Filesystem, ResourceLocation};

impl Editor {
    pub(crate) const OUTSIDE_WORKSPACE: &str = "readonly — outside workspace (:set noro to edit)";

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
        match self.navigation_target(location) {
            Ok(target) => self.request_target_in(target, intent, destination),
            Err(message) => self.world.message = message,
        }
    }

    pub(crate) fn navigation_target(
        &self,
        location: ResourceLocation,
    ) -> Result<FileTarget, String> {
        match location.filesystem {
            Filesystem::Local if !location.path.is_absolute() => {
                Err(strop_core::workspace::AddressError::RelativePath.to_string())
            }
            Filesystem::Local => Ok(FileTarget::Local(location.path)),
            Filesystem::Remote(endpoint) => {
                let seed = self.remote_file_for(&endpoint).ok_or_else(|| {
                    trace::services::rejected(
                        &*self.scheduler.trace_sink,
                        "lsp",
                        "remote navigation endpoint lost",
                    );
                    "lsp: the remote workspace for this target was closed".to_owned()
                })?;
                seed.with_path(location.path)
                    .map(|file| FileTarget::Remote(file.into()))
                    .map_err(|error| {
                        trace::services::rejected(
                            &*self.scheduler.trace_sink,
                            "lsp",
                            "remote navigation target invalid",
                        );
                        format!("lsp: remote target invalid: {error}")
                    })
            }
        }
    }

    pub(crate) fn finish_lsp_jump(
        &mut self,
        target: strop_core::id::DocumentId,
        position: strop_lsp::ServerPosition,
        context: strop_lsp::ReplyContext,
        destination: OpenDestination,
    ) -> bool {
        if !self.lsp_context_fresh(&context) {
            trace::services::rejected(
                &*self.scheduler.trace_sink,
                "lsp",
                "navigation changed while target was loading",
            );
            return false;
        }
        let Some(binding) = self.lsp_state.bindings.get(&context.stamp.document) else {
            return false;
        };
        let root = binding.root.clone();
        self.lsp_state.navigation = None;
        let landed = self.land_server_location(target, position, context, destination, &root);
        if landed && context.kind != strop_lsp::RequestKind::SwitchHeader {
            let line = self.buf().line_of(self.head());
            let start = self.buf().line_start(line);
            let end = self.buf().line_end(line);
            self.flash(strop_core::Range::charwise(start, end));
        }
        landed
    }

    /// A reference step is owned by the frozen list, not by the original
    /// request. Its root still governs outside-workspace protection.
    pub(crate) fn land_server_location(
        &mut self,
        target: strop_core::id::DocumentId,
        position: strop_lsp::ServerPosition,
        context: strop_lsp::ReplyContext,
        destination: OpenDestination,
        root: &std::path::Path,
    ) -> bool {
        let Some(target_doc) = self.world.docs.get(target) else {
            return false;
        };
        let outside = match &target_doc.source {
            // A remote target is outside the workspace when its remote
            // path leaves the binding's remote root — never by
            // comparing against local paths.
            crate::editor::document::DocumentSource::Remote(file) => {
                !file.file.path().starts_with(root)
            }
            _ => target_doc
                .buf()
                .path
                .as_ref()
                .is_some_and(|path| !self.world.cwd.join(path).starts_with(root)),
        };
        let head = position
            .navigation_offset(target_doc.buf(), context.encoding)
            .get();
        self.begin_jump_in(destination);
        self.switch_to_target(target);
        if outside && !self.buf().readonly {
            self.set_readonly(strop_core::ReadonlyReason::OutsideWorkspace);
            self.world.message = Self::OUTSIDE_WORKSPACE.into();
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
            .filter(|b| b.server == context.stamp.server && b.root == root)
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
        true
    }
}
