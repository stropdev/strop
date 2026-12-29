use super::*;

impl Editor {
    pub(super) fn start_filesystem_preparation(
        &mut self,
        key: FsKey,
        work: impl FnOnce(worker::CancelToken) -> Outcome<PreparedFilesystem> + Send + 'static,
    ) -> Result<(), String> {
        if self.files.filesystem.pending() || self.files.filesystem.pending.is_some() {
            return Err("finish the current filesystem request or review first".into());
        }
        let request = self
            .scheduler
            .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
            .map_err(|error| error.message)?
            .id;
        let ticket = Ticket { request, key };
        self.files.filesystem.preparing = Some(ticket.clone());
        self.world.message = "preparing the changes; nothing applied yet".into();
        let tx = self.files.io.tx.clone();
        let recorded = ticket.key.clone();
        let job = crate::effect::EngineJob::worker(
            "filesystem.prepare",
            &recorded,
            "strop-fs-prepare",
            move |outcome| {
                strop_core::shutdown::send_or_shutdown(
                    &tx,
                    IoEvent::Filesystem(Box::new(FsEvent::Prepared(Box::new(Completion {
                        ticket,
                        outcome,
                    })))),
                );
            },
            work,
        );
        self.launch_engine_job(request, job);
        Ok(())
    }
}
