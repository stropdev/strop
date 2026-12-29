//! Model ownership of discovered project placements. Native directory evidence lives
//! on the discovery worker; replay uses only the recorded terminal decision.
use super::super::attach::member::{Job, Request};
use super::super::*;
use std::sync::{Arc, OnceLock};
use strop_core::id::DocumentId;

impl Editor {
    pub(super) fn lsp_member_request(
        &mut self,
        args: &attach::AttachArgs,
        document: Option<DocumentId>,
    ) -> Option<Request> {
        if args.target != Filesystem::Local || !args.path.starts_with(&self.world.cwd) {
            return None;
        }
        let attach = &mut self.lsp_state.attach;
        let candidates = attach
            .attached
            .iter()
            .filter(|a| {
                a.target == args.target
                    && a.language == args.language
                    && args.path.starts_with(&a.root)
            })
            .filter_map(|a| Some((a.server, attach.members.servers.get(&a.server)?.clone())))
            .collect();
        let witness = Arc::new(OnceLock::new());
        attach.members.jobs.insert(
            args.ticket,
            Job {
                document,
                witness: witness.clone(),
            },
        );
        Some(Request {
            io: self.scheduler.port().picker_io(),
            target: args.path.clone(),
            warm: document.is_none(),
            witness,
            candidates,
        })
    }

    pub(super) fn lsp_accept_member_file(
        &mut self,
        job: &Job,
        key: &attach::AttachKey,
        server: ServerId,
    ) {
        let Some(document) = job.document else { return };
        if self
            .lsp_document_location(document)
            .is_some_and(|doc| doc.filesystem == key.target && doc.path == key.path)
        {
            if self
                .lsp_state
                .bindings
                .get(&document)
                .is_some_and(|b| b.server != server || b.path != key.path)
            {
                self.lsp_close_document(document);
            }
            self.lsp_state.jump_contexts.remove(&document);
            self.lsp_state
                .attach
                .members
                .documents
                .insert(document, (key.path.clone(), server));
            self.lsp_did_open_document(document);
        }
    }
}
