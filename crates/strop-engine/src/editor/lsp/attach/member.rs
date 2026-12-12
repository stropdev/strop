//! Local project authority. Only workers touch native evidence. A warm
//! proposal and an opened file use the same boundary/config/trust resolution.
use super::{ServerId, ServerSpec, WorkerId};
use rustix::fs::{openat2, Mode, OFlags, ResolveFlags, CWD};
use std::collections::HashMap;
use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use strop_core::{id::DocumentId, worker::CancelToken};
use strop_lsp::languages::Languages;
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
fn open_below(anchor: &File, path: &Path, flags: OFlags) -> io::Result<File> {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    Ok(openat2(
        anchor,
        path,
        flags | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
    )?
    .into())
}
fn open_directory(path: &Path) -> io::Result<File> {
    Ok(openat2(
        CWD,
        path,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?
    .into())
}

pub(super) struct Resolved {
    pub languages: Languages,
    pub root: PathBuf,
    pub pin: Pin,
}
pub(super) struct Pin {
    pub project: PathBuf,
    cwd: File,
    identity: (u64, u64),
    target: File,
    target_path: CString,
}
impl Request {
    fn observe(&self, workspace: &Path, cancelled: &dyn Fn() -> bool) -> Option<Project> {
        self.io
            .as_ref()?
            .observe_target(workspace, &self.target, cancelled)
    }

    pub(super) fn resolve(
        &self,
        workspace: &Path,
        directory: &Path,
        language: &str,
        xdg: Option<&Path>,
        token: &CancelToken,
    ) -> io::Result<Option<Resolved>> {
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
        let member = open_directory(&project)?;
        let relative = self
            .target
            .strip_prefix(&project)
            .map_err(|_source| denied("outside project"))?;
        let target = open_below(&member, relative, OFlags::PATH)?;
        let ty = target.metadata()?.file_type();
        if (self.warm && !ty.is_dir()) || (!self.warm && !ty.is_file()) {
            return Err(denied("project target changed type"));
        }
        // Both discoveries start at exactly the observed project.
        if self.warm && (project != self.target || !owner.proposes_language(language)) {
            return Err(denied(
                "project or warm language no longer matches discovery",
            ));
        }
        let pin_dir = |path: &Path| match path.strip_prefix(&project) {
            Ok(rel) => open_below(&member, rel, OFlags::PATH | OFlags::DIRECTORY),
            Err(_) => open_directory(path),
        };
        // Preserve the existing nearest project layer. Read its bytes from
        // the same directory handle that will anchor its trusted command.
        let mut layer = None;
        for ancestor in directory.ancestors() {
            if cancelled() {
                return Err(denied("project generation retired"));
            }
            let dir = pin_dir(ancestor)?;
            let relative = Path::new(".strop/languages.toml");
            match open_below(&dir, relative, OFlags::RDONLY | OFlags::NONBLOCK) {
                Ok(file) if file.metadata()?.is_file() => {
                    let languages = Languages::load_opened(xdg, &ancestor.join(relative), file);
                    layer = Some((languages, ancestor.to_owned(), dir));
                    break;
                }
                Ok(_) => return Err(denied("project configuration is not a regular file")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(error),
            }
        }
        let (languages, root, cwd) = match layer {
            Some(layer) => layer,
            None => {
                // A marker supplies ordinary discovery's directory fallback;
                // it doesn't override the established Git root (#243).
                let root = strop_lsp::registry::workspace_root(&project, workspace);
                let dir = pin_dir(&root)?;
                (Languages::load(xdg, None), root, dir)
            }
        };
        let meta = cwd.metadata()?;
        let pin = Pin {
            project: owner.root,
            cwd,
            identity: (meta.dev(), meta.ino()),
            target,
            target_path: CString::new(self.target.as_os_str().as_bytes())?,
        };
        pin.check(&root)?;
        Ok(Some(Resolved {
            languages,
            root,
            pin,
        }))
    }

    /// The runtime launches later than discovery. Check the exact eligible
    /// target there, not just a flag set when a watcher eventually reports
    /// a change.
    pub(super) fn launch_check(
        &self,
        workspace: &Path,
        project: &Path,
        language: &'static str,
    ) -> impl FnOnce() -> io::Result<()> + Send + 'static {
        let (workspace, project) = (workspace.to_owned(), project.to_owned());
        let (target, warm) = (self.target.clone(), self.warm);
        let io = self.io.clone();
        move || {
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
        }
    }

    pub(super) fn reusable(&self, pin: &Pin, spec: &ServerSpec<'_>) -> Option<ServerId> {
        for (server, candidate) in &self.candidates {
            if candidate.get().is_some_and(|i| {
                i.dir == pin.identity
                    && i.name == spec.name
                    && i.command == spec.command
                    && i.args == spec.args
                    && i.options.as_ref() == spec.init_options
            }) {
                return Some(*server);
            }
        }
        self.witness.get_or_init(|| Instance {
            dir: pin.identity,
            name: spec.name.to_owned(),
            command: spec.command.to_owned(),
            args: spec.args.to_owned(),
            options: spec.init_options.cloned(),
        });
        None
    }
}

impl Pin {
    pub(super) fn probe_root(&self) -> PathBuf {
        use std::os::fd::AsRawFd;
        format!("/proc/self/fd/{}", self.cwd.as_raw_fd()).into()
    }
    fn check(&self, root: &Path) -> io::Result<()> {
        let native = open_directory(root)?.metadata()?;
        if (native.dev(), native.ino()) != self.identity {
            return Err(denied("project directory was replaced"));
        }
        same_file(&self.target_path, &self.target)
    }
    pub(super) fn command(self, spec: &ServerSpec<'_>, root: &Path) -> io::Result<Command> {
        let root = CString::new(root.as_os_str().as_bytes())?;
        let mut command = Command::new(spec.command);
        command.args(spec.args);
        // SAFETY: only raw filesystem syscalls and atomics after fork. All
        // C strings and file handles are prepared before entering the child.
        // fchdir uses the retained fd even if the logical path changes after
        // the comparison: exec never traverses a substituted cwd symlink.
        unsafe {
            command.pre_exec(move || {
                same_file(&root, &self.cwd)?;
                same_file(&self.target_path, &self.target)?;
                rustix::process::fchdir(&self.cwd)?;
                Ok(())
            });
        }
        Ok(command)
    }
}
fn same_file(path: &CString, expected: &File) -> io::Result<()> {
    let fd = openat2(
        CWD,
        path.as_c_str(),
        OFlags::PATH | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::NO_SYMLINKS,
    )?;
    let a = rustix::fs::fstat(fd)?;
    let b = rustix::fs::fstat(expected)?;
    if a.st_dev == b.st_dev && a.st_ino == b.st_ino {
        Ok(())
    } else {
        Err(rustix::io::Errno::STALE.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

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
            io: Some(Arc::new(strop_picker::io::LocalPickerIo)),
            target: root.join(target),
            warm,
            witness: Arc::default(),
            candidates: vec![],
        }
    }

    fn resolve(root: &Path, r: &Request) -> io::Result<Resolved> {
        let (token, _handle) = CancelToken::standalone();
        let dir = if r.warm {
            r.target.as_path()
        } else {
            r.target.parent().unwrap()
        };
        r.resolve(root, dir, "rust", None, &token)?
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
        assert!(warm.reusable(&observed.pin, &spec).is_none());
        let mut cold = request(root, "member/src/mod.rs", false);
        let id = ServerId::new(9);
        cold.candidates.push((id, warm.witness.clone()));
        let before = resolve(root, &cold).unwrap();
        assert_eq!(before.root, observed.root);
        assert_eq!(cold.reusable(&before.pin, &spec), Some(id));
        fs::write(root.join("member/src/Cargo.toml"), "").unwrap();
        let after = resolve(root, &cold).unwrap();
        assert_eq!(after.root, root.join("member/src"));
        assert!(cold.reusable(&after.pin, &spec).is_none());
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
        assert!(super::super::trust_refusal(&spec, None, &resolved.root).is_some());
    }

    #[test]
    fn launch_check_refuses_marker_removal_without_waiting_for_notify() {
        let temp = tree();
        let root = temp.path();
        let request = request(root, "member", true);
        let resolved = resolve(root, &request).unwrap();
        let check = request.launch_check(root, &resolved.pin.project, "rust");
        fs::remove_file(root.join("member/Cargo.toml")).unwrap();
        assert!(check().is_err());
    }

    #[test]
    fn command_rechecks_the_native_directory_at_actual_exec() {
        let temp = tree();
        let root = temp.path();
        let request = request(root, "member", true);
        let resolved = resolve(root, &request).unwrap();
        let spec = ServerSpec {
            name: "pwd",
            command: "/bin/pwd",
            args: &[],
            init_options: None,
            project_executable: false,
            install_hint: None,
        };
        let mut command = resolved.pin.command(&spec, &resolved.root).unwrap();
        let output = command.output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            output.stdout,
            format!("{}\n", root.join("member").display()).as_bytes()
        );
        fs::rename(root.join("member"), root.join("former")).unwrap();
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), root.join("member")).unwrap();
        assert!(
            command.output().is_err(),
            "substituted directory must not execute"
        );
    }
}
