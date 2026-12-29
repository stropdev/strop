//! Textual resource entry and reload share one typed navigation owner.
use super::{Document, Editor, OpenIntent};
use strop_core::id::DocumentId;
use strop_core::worker::CancelReason;

impl Editor {
    pub(crate) fn cancel_lsp_open_from(&mut self, document: DocumentId) {
        if self
            .files
            .io
            .navigation
            .as_ref()
            .filter(|nav| {
                nav.visit
                    .as_ref()
                    .is_none_or(|visit| visit.reference_step_root().is_none())
            })
            .and_then(|nav| self.files.io.open.get(&nav.request))
            .is_some_and(|key| {
                matches!(&key.intent, OpenIntent::LspLocation { context, .. }
                if context.stamp.document == document)
            })
        {
            self.cancel_open(CancelReason::Superseded);
        }
    }

    pub(crate) fn request_user_open(&mut self, path: &str, intent: OpenIntent) {
        match Self::directory_operand_from(self.open_context(), path) {
            Ok(target) => {
                self.push_jump();
                self.request_target(target, intent);
            }
            Err(error) => self.world.message = error,
        }
    }
    /// A host drop (#409) still refuses a dirty buffer. Unlike an explicit
    /// `:e FILE`, it may not be an intentional request to switch away.
    pub(crate) fn open_dropped(&mut self, path: &str) {
        let path = match dropped_path(path) {
            Ok(path) => path,
            Err(refusal) => {
                self.world.message = refusal;
                return;
            }
        };
        if self.buf().is_dirty() {
            self.world.message = format!(
                "unsaved changes — save first, or :e {} to keep this buffer",
                path.display()
            );
            return;
        }
        let location = strop_core::workspace::ResourceLocation::local(path);
        match crate::files::FileTarget::from_location(&location) {
            Ok(target) => {
                self.push_jump();
                self.request_target(target, OpenIntent::Switch { readonly: false });
            }
            Err(error) => self.world.message = error.to_string(),
        }
    }
    pub(crate) fn refresh_current_resource(&mut self) -> bool {
        if self.refresh_directory() {
            return true;
        }
        let Some(target) = self.cur().file_target(&self.world.cwd) else {
            return false;
        };
        self.request_target(target, OpenIntent::Refresh);
        true
    }
    /// A pending jump is a traversal from a particular place, not a request
    /// to switch files after the user has moved on to another command.
    pub(in crate::editor) fn cancel_jump_open(&mut self) {
        if self
            .files
            .io
            .navigation
            .as_ref()
            .and_then(|nav| self.files.io.open.get(&nav.request))
            .is_some_and(|key| matches!(key.intent, OpenIntent::Jump(_)))
        {
            self.cancel_open(CancelReason::Superseded);
        }
    }

    /// Revoke before signalling; queued success can no longer own navigation.
    pub(crate) fn cancel_open(&mut self, reason: CancelReason) -> bool {
        let Some(super::Navigation { request, .. }) = self.files.io.navigation.take() else {
            return false;
        };
        self.files.io.open.remove(&request);
        if let Some(handle) = self.scheduler.handles.remove(&request) {
            handle.cancel(reason);
        }
        true
    }
    pub(super) fn finish_refresh(&mut self, document: DocumentId, mut replacement: Document) {
        self.cancel_cmdline();
        if self.world.docs.get(document).is_none() {
            return;
        }
        if matches!(replacement.source, super::super::DocumentSource::File) {
            replacement
                .meta()
                .set_readonly_flag(self.doc(document).buf().readonly);
        }
        let label = if replacement.directory_metadata_ref().is_some() {
            "folder"
        } else if replacement.remote_metadata().is_some() {
            "remote snapshot"
        } else {
            "file"
        };
        match self.publish_source_snapshot(document, replacement) {
            Ok(()) => {
                self.world.message = if self.filename_draft(document).is_some()
                    && self.doc(document).buf().is_dirty()
                {
                    "reloaded; your pending changes are kept".into()
                } else {
                    format!("{label} refreshed")
                }
            }
            Err(error) => self.world.message = format!("{label} refresh failed: {error}"),
        }
    }
}

/// The longest path a drop may carry (`PATH_MAX`).
const MAX_DROPPED_PATH: usize = 4096;

/// What a dropped path must be before the editor looks at it: absolute, not empty, no NUL and
/// short. The window converted it; `file://` and `ssh://` are not paths, so a drop is always a
/// local file.
fn dropped_path(path: &str) -> Result<std::path::PathBuf, String> {
    if path.is_empty() || path.len() > MAX_DROPPED_PATH || path.contains('\0') {
        return Err("cannot open the dropped file: not a usable path".into());
    }
    if !path.starts_with('/') {
        return Err(format!(
            "cannot open the dropped file: {path} is not an absolute path"
        ));
    }
    Ok(std::path::PathBuf::from(path))
}

#[cfg(test)]
mod dropped_tests {
    use super::*;

    #[test]
    fn only_a_short_absolute_path_is_taken() {
        assert_eq!(
            dropped_path("/mnt/c/a b/日本.rs").unwrap(),
            std::path::PathBuf::from("/mnt/c/a b/日本.rs")
        );
        for bad in ["", "a.rs", "C:\\a.rs", "ssh://h/a", "file:///a", "/a\0b"] {
            assert!(dropped_path(bad).is_err(), "{bad:?}");
        }
        assert!(dropped_path(&format!("/{}", "a".repeat(MAX_DROPPED_PATH))).is_err());
        assert!(dropped_path(&format!("/{}", "a".repeat(MAX_DROPPED_PATH - 1))).is_ok());
    }
}
