//! Local project authority. Only workers touch native evidence via
//! [`strop_lsp::port::LspHostPort`]. A warm proposal and an opened file use
//! the same boundary/config/trust resolution.
use super::{ServerId, ServerSpec, WorkerId};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use strop_core::{id::DocumentId, worker::CancelToken};
use strop_lsp::port::{LspHostPort, PinnedProject, ResolvedLocalMember};
use strop_picker::io::PickerIo;
use strop_picker::Project;

#[derive(Default)]
pub(in crate::editor::lsp) struct Placements {
    pub jobs: HashMap<WorkerId, Job>,
    pub servers: HashMap<ServerId, Witness>,
    /// A verified file, not a prefix grant for every name under a warm root.
    pub documents: HashMap<DocumentId, (PathBuf, ServerId)>,
}
pub(in crate::editor::lsp) struct Job {
    pub document: Option<DocumentId>,
    pub witness: Witness,
}
pub(in crate::editor::lsp) type Witness = Arc<OnceLock<Instance>>;

/// Reuse requires the same native cwd and actual resolved launch settings,
/// not merely another server with the same registry name.
#[derive(PartialEq)]
pub(in crate::editor::lsp) struct Instance {
    dir: (u64, u64),
    name: String,
    command: String,
    args: Vec<String>,
    options: Option<serde_json::Value>,
}
pub(crate) struct Request {
    pub(in crate::editor::lsp) io: Option<Arc<dyn PickerIo>>,
    pub(in crate::editor::lsp) target: PathBuf,
    pub(in crate::editor::lsp) warm: bool,
    pub(in crate::editor::lsp) witness: Witness,
    pub(in crate::editor::lsp) candidates: Vec<(ServerId, Witness)>,
}

fn denied(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, reason)
}

impl Request {
    fn observe(&self, workspace: &Path, cancelled: &dyn Fn() -> bool) -> Option<Project> {
        self.io
            .as_ref()?
            .observe_target(workspace, &self.target, cancelled)
    }

    pub(super) fn resolve(
        &self,
        host: &dyn LspHostPort,
        workspace: &Path,
        directory: &Path,
        language: &str,
        xdg: Option<&Path>,
        token: &CancelToken,
    ) -> io::Result<Option<ResolvedLocalMember>> {
        let cancelled = || token.is_cancelled();
        let owner = self.observe(workspace, &cancelled);
        if !self.warm && owner.as_ref().is_none_or(|p| !p.discovered()) {
            // Ordinary loose/new files keep the config/Git/file-directory
            // resolver. An ignored target cannot adopt a warmed project.
            if owner.is_none() && !self.candidates.is_empty() {
                return Err(denied("workspace discovery did not observe this target"));
            }
            return Ok(None);
        }
        let owner =
            owner.ok_or_else(|| denied("workspace discovery did not observe this target"))?;
        let project = workspace.join(&owner.root);
        // Both discoveries start at exactly the observed project.
        if self.warm && (project != self.target || !owner.proposes_language(language)) {
            return Err(denied(
                "project or warm language no longer matches discovery",
            ));
        }
        host.resolve_member(
            workspace,
            &owner.root,
            &self.target,
            directory,
            self.warm,
            xdg,
            &cancelled,
        )
        .map(Some)
    }

    /// The runtime launches later than discovery. Check the exact eligible
    /// target there, not just a flag set when a watcher eventually reports
    /// a change.
    pub(super) fn launch_check(
        &self,
        workspace: &Path,
        project: &Path,
        language: &'static str,
    ) -> Box<dyn FnOnce() -> io::Result<()> + Send> {
        let (workspace, project) = (workspace.to_owned(), project.to_owned());
        let (target, warm) = (self.target.clone(), self.warm);
        let io = self.io.clone();
        Box::new(move || {
            let eligible = io
                .and_then(|io| io.observe_target(&workspace, &target, &|| false))
                .is_some_and(|owner| {
                    owner.root == project
                        && owner.discovered()
                        && (!warm || owner.proposes_language(language))
                });
            if !eligible {
                return Err(denied("workspace target no longer has its observed owner"));
            }
            Ok(())
        })
    }

    pub(super) fn reusable(
        &self,
        pin: &dyn PinnedProject,
        spec: &ServerSpec<'_>,
    ) -> Option<ServerId> {
        let identity = pin.identity();
        for (server, candidate) in &self.candidates {
            if candidate.get().is_some_and(|i| {
                i.dir == identity
                    && i.name == spec.name
                    && i.command == spec.command
                    && i.args == spec.args
                    && i.options.as_ref() == spec.init_options
            }) {
                return Some(*server);
            }
        }
        self.witness.get_or_init(|| Instance {
            dir: identity,
            name: spec.name.to_owned(),
            command: spec.command.to_owned(),
            args: spec.args.to_owned(),
            options: spec.init_options.cloned(),
        });
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tree() -> tempfile::TempDir {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir_all(temp.path().join(".strop")).unwrap();
        fs::create_dir_all(temp.path().join("member/src")).unwrap();
        fs::write(temp.path().join("member/Cargo.toml"), "").unwrap();
        fs::write(temp.path().join("member/src/mod.rs"), "").unwrap();
        temp
    }

    fn request(root: &Path, target: &str, warm: bool) -> Request {
        Request {
            io: Some(strop_host::picker::port(&strop_host::cap::mint_host_caps())),
            target: root.join(target),
            warm,
            witness: Arc::default(),
            candidates: vec![],
        }
    }

    fn resolve(root: &Path, r: &Request) -> io::Result<ResolvedLocalMember> {
        let (token, _handle) = CancelToken::standalone();
        let dir = if r.warm {
            r.target.as_path()
        } else {
            r.target.parent().unwrap()
        };
        let host = strop_host::lsp::host_port(&strop_host::cap::mint_host_caps());
        r.resolve(&*host, root, dir, "rust", None, &token)?
            .ok_or_else(|| denied("not a project"))
    }

    #[test]
    fn warm_and_cold_agree_unless_a_more_specific_owner_or_ignore_applies() {
        let temp = tree();
        let root = temp.path();
        let warm = request(root, "member", true);
        let cold = request(root, "member/src/mod.rs", false);
        assert_eq!(resolve(root, &warm).unwrap().root, root.join("member"));
        assert_eq!(resolve(root, &cold).unwrap().root, root.join("member"));
        fs::write(root.join("member/src/Cargo.toml"), "").unwrap();
        assert_eq!(resolve(root, &cold).unwrap().root, root.join("member/src"));
        fs::write(root.join("member/src/.ignore"), "mod.rs\n").unwrap();
        assert!(resolve(root, &cold).is_err());
    }

    #[test]
    fn marker_only_cold_open_reuses_warm_owner_but_not_for_a_nested_or_ignored_file() {
        let temp = tree();
        let root = temp.path();
        let warm = request(root, "member", true);
        let observed = resolve(root, &warm).unwrap();
        let spec = strop_lsp::registry::for_extension(".rs", &observed.languages).unwrap();
        assert!(warm.reusable(&*observed.pin, &spec).is_none());
        let mut cold = request(root, "member/src/mod.rs", false);
        let id = ServerId::new(9);
        cold.candidates.push((id, warm.witness.clone()));
        let before = resolve(root, &cold).unwrap();
        assert_eq!(before.root, observed.root);
        assert_eq!(cold.reusable(&*before.pin, &spec), Some(id));
        fs::write(root.join("member/src/Cargo.toml"), "").unwrap();
        let after = resolve(root, &cold).unwrap();
        assert_eq!(after.root, root.join("member/src"));
        assert!(cold.reusable(&*after.pin, &spec).is_none());
        fs::write(root.join("member/src/.ignore"), "mod.rs\n").unwrap();
        assert!(resolve(root, &cold).is_err());
    }

    #[test]
    fn ancestor_config_owns_the_cold_command() {
        let temp = tree();
        let root = temp.path();
        fs::write(
            root.join(".strop/languages.toml"),
            "[language-server.rust-analyzer]\ncommand='./bin/ra'\n",
        )
        .unwrap();
        let resolved = resolve(root, &request(root, "member/src/mod.rs", false)).unwrap();
        assert_eq!(resolved.root, root);
        let spec = strop_lsp::registry::for_extension(".rs", &resolved.languages).unwrap();
        assert!(spec.project_executable);
        let local = crate::editor::namespace::LocalFs::default();
        assert!(
            super::super::trust_refusal(local.as_port(), &spec, None, &resolved.root).is_some()
        );
    }

    #[test]
    fn launch_check_refuses_marker_removal_without_waiting_for_notify() {
        let temp = tree();
        let root = temp.path();
        let request = request(root, "member", true);
        let resolved = resolve(root, &request).unwrap();
        let check = request.launch_check(root, resolved.pin.project(), "rust");
        fs::remove_file(root.join("member/Cargo.toml")).unwrap();
        assert!(check().is_err());
    }
}
