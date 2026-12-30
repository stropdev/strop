//! Host implementation of [`strop_lsp::port::LspClient`] and
//! [`strop_lsp::port::LspHostPort`] (#500): local/remote `languages.toml`
//! discovery, `PATH`/metadata executability probing, `openat2`-pinned project
//! directories, and language server process spawning.

use crate::cap::{HostCaps, LocalFs, Programs};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read as _};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use ropey::Rope;
use rustix::fs::{OFlags, ResolveFlags, CWD};
use strop_core::id::{BufferRevision, DocumentId};
use strop_core::remote::ExecHost;
use strop_core::worker::CancelReason;
use strop_lsp::completion::{CompletionCall, CompletionSink, CompletionWake, PendingCompletion};
use strop_lsp::languages::{Languages, LayerText, RemoteLayer};
use strop_lsp::port::{Events, LspClient, LspHostPort, PinnedProject, ResolvedLocalMember};
use strop_lsp::protocol::{PendingRequest, RequestInput, RequestRefusal, RequestStamp, ServerId};
use strop_lsp::registry::{CommandStatus, ServerSpec};
use strop_lsp::target::Workspace;
use strop_lsp::ServerCaps;

use crate::process::{PinnedDirectory, ProcessRequest};

use super::Client;

impl LspClient for Client {
    fn id(&self) -> ServerId {
        Client::id(self)
    }

    fn caps(&self) -> &ServerCaps {
        Client::caps(self)
    }

    fn workspace(&self) -> &Workspace {
        Client::workspace(self)
    }

    fn did_open(
        &self,
        document: DocumentId,
        revision: BufferRevision,
        path: &Path,
        language_id: &str,
        text: Rope,
    ) -> bool {
        Client::did_open(self, document, revision, path, language_id, text)
    }

    fn did_change(
        &self,
        document: DocumentId,
        revision: BufferRevision,
        path: &Path,
        text: Rope,
    ) -> bool {
        Client::did_change(self, document, revision, path, text)
    }

    fn did_close(&self, document: DocumentId, path: &Path) {
        Client::did_close(self, document, path)
    }

    fn did_rename_files(&self, files: Vec<(PathBuf, PathBuf)>) {
        Client::did_rename_files(self, files);
    }

    fn prepare_request(&self, input: RequestInput) -> Result<PendingRequest, RequestRefusal> {
        Client::prepare_request(self, input)
    }

    fn launch_request(&self, request: PendingRequest) {
        Client::launch_request(self, request);
    }

    fn workspace_symbols(&self, generation: u64, query: &str) -> Result<(), RequestRefusal> {
        Client::workspace_symbols(self, generation, query)
    }

    fn will_rename_files(
        &self,
        input: RequestInput,
        files: Vec<(PathBuf, PathBuf)>,
    ) -> Result<RequestStamp, RequestRefusal> {
        Client::will_rename_files(self, input, files)
    }

    fn wake_completion_when_available(&self, wake: &CompletionWake) {
        Client::wake_completion_when_available(self, wake);
    }

    fn prepare_completion(
        &self,
        input: RequestInput,
        call: CompletionCall,
    ) -> Result<PendingCompletion, RequestRefusal> {
        Client::prepare_completion(self, input, call)
    }

    fn launch_completion(
        &self,
        pending: PendingCompletion,
        observer: &CompletionSink,
    ) -> Result<(), RequestRefusal> {
        Client::launch_completion(self, pending, observer)
    }

    fn cancel_completion(&self, stamp: RequestStamp, reason: CancelReason) {
        Client::cancel_completion(self, stamp, reason)
    }

    fn reply_apply_edit(&self, request_id: u64, applied: bool, failure_reason: Option<String>) {
        Client::reply_apply_edit(self, request_id, applied, failure_reason);
    }

    fn shutdown(&self) {
        Client::shutdown(self);
    }

    fn wait(&self, timeout: Duration) {
        Client::wait(self, timeout);
    }
}

/// The server as a local process in `root`.
pub fn local_command(
    programs: &Programs,
    spec: &ServerSpec<'_>,
    root: &Path,
) -> io::Result<Command> {
    let mut command = programs.command(spec.command)?;
    command.args(spec.args).current_dir(root);
    Ok(command)
}

/// Project layer (0012 §1): start in `directory` itself, then walk up.
pub fn project_path(files: LocalFs, directory: &Path) -> Option<PathBuf> {
    const LAYER: &str = ".strop/languages.toml";
    let mut probe = PathBuf::with_capacity(directory.as_os_str().len() + 1 + LAYER.len());
    probe.push(directory);
    loop {
        probe.push(LAYER);
        if files.is_file(&probe) {
            return Some(probe);
        }
        probe.pop(); // languages.toml
        probe.pop(); // .strop
        if !probe.pop() {
            return None;
        }
    }
}

fn read_layer_text(files: LocalFs, path: &Path) -> Result<Option<String>, String> {
    match files.read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn load_languages_from_paths(
    files: LocalFs,
    xdg: Option<&Path>,
    project: Option<&Path>,
) -> Languages {
    let xdg_read = xdg.map(|path| (path, read_layer_text(files, path)));
    let project_read = project.map(|path| (path, read_layer_text(files, path)));
    Languages::load_layers(
        xdg_read.as_ref().map(|(path, content)| LayerText {
            path,
            content: match content {
                Ok(text) => Ok(text.as_deref()),
                Err(error) => Err(error.clone()),
            },
        }),
        project_read.as_ref().map(|(path, content)| LayerText {
            path,
            content: match content {
                Ok(text) => Ok(text.as_deref()),
                Err(error) => Err(error.clone()),
            },
        }),
    )
}

fn load_opened_project(
    files: LocalFs,
    xdg: Option<&Path>,
    path: &Path,
    mut file: File,
) -> Languages {
    let xdg_read = xdg.map(|path| (path, read_layer_text(files, path)));
    let mut text = String::new();
    let project_read = match file.read_to_string(&mut text) {
        Ok(_) => Ok(Some(text)),
        Err(error) => Err(error.to_string()),
    };
    Languages::load_layers(
        xdg_read.as_ref().map(|(path, content)| LayerText {
            path,
            content: match content {
                Ok(text) => Ok(text.as_deref()),
                Err(error) => Err(error.clone()),
            },
        }),
        Some(LayerText {
            path,
            content: match &project_read {
                Ok(text) => Ok(text.as_deref()),
                Err(error) => Err(error.clone()),
            },
        }),
    )
}

/// Workspace root starting in `directory`: its nearest Git root, else itself.
pub fn workspace_root(files: LocalFs, directory: &Path, cwd: &Path) -> PathBuf {
    let joined;
    let directory = if directory.is_absolute() {
        directory
    } else {
        joined = cwd.join(directory);
        &joined
    };
    let mut probe = PathBuf::with_capacity(directory.as_os_str().len() + 5);
    probe.push(directory);
    loop {
        probe.push(".git");
        let repository = files.exists(&probe);
        probe.pop();
        if repository {
            return probe;
        }
        if !probe.pop() {
            probe.push(directory);
            return probe;
        }
    }
}

/// Pre-spawn executability check settled by metadata alone (0033 §3).
pub fn command_status(
    files: LocalFs,
    spec: &ServerSpec<'_>,
    root: &Path,
    path: Option<&OsStr>,
) -> CommandStatus {
    let command = spec.command;
    if spec.absolute_command() || command.contains(std::path::is_separator) {
        return file_status(files, &root.join(command));
    }
    let Some(path) = path else {
        return CommandStatus::Unrunnable("not found on PATH");
    };
    for dir in std::env::split_paths(path) {
        let candidate = if dir.as_os_str().is_empty() {
            root.join(command)
        } else {
            dir.join(command)
        };
        if let CommandStatus::Executable = file_status(files, &candidate) {
            return CommandStatus::Executable;
        }
    }
    CommandStatus::Unrunnable("not found on PATH")
}

fn file_status(files: LocalFs, path: &Path) -> CommandStatus {
    match files.metadata(path) {
        Ok(metadata) if metadata.is_file() && executable(&metadata) => CommandStatus::Executable,
        Ok(_) => CommandStatus::Unrunnable("not executable"),
        Err(_) => CommandStatus::Unrunnable("no such file"),
    }
}

fn executable(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

fn denied(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, reason)
}

fn open_below(files: LocalFs, anchor: &File, path: &Path, flags: OFlags) -> io::Result<File> {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    Ok(files
        .open_resolved(
            anchor,
            path,
            flags | OFlags::CLOEXEC,
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
        )?
        .into())
}

fn open_directory(files: LocalFs, path: &Path) -> io::Result<File> {
    Ok(files
        .open_resolved(
            CWD,
            path,
            OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
            ResolveFlags::NO_SYMLINKS,
        )?
        .into())
}

struct HostPinnedProject {
    programs: Programs,
    files: LocalFs,
    project: PathBuf,
    identity: (u64, u64),
    pinned: PinnedDirectory,
}

impl HostPinnedProject {
    fn check(&self, root: &Path) -> io::Result<()> {
        let native = open_directory(self.files, root)?.metadata()?;
        if (native.dev(), native.ino()) != self.identity {
            return Err(denied("project directory was replaced"));
        }
        self.pinned.target_unchanged()
    }

    fn command(self, spec: &ServerSpec<'_>) -> io::Result<Command> {
        ProcessRequest {
            program: spec.command.into(),
            args: spec.args.iter().map(Into::into).collect(),
            cwd: None,
            pin: Some(self.pinned),
            env: Vec::new(),
            input: None,
            timeout: None,
        }
        .command(&self.programs)
    }
}

impl PinnedProject for HostPinnedProject {
    fn project(&self) -> &Path {
        &self.project
    }

    fn identity(&self) -> (u64, u64) {
        self.identity
    }

    fn probe_root(&self) -> PathBuf {
        self.pinned.probe_root()
    }

    fn spawn(
        self: Box<Self>,
        spec: &ServerSpec<'_>,
        workspace: Workspace,
        events: Events,
        launch_check: Box<dyn FnOnce() -> io::Result<()> + Send>,
    ) -> Result<Arc<dyn LspClient>, String> {
        let files = self.files;
        let command = (*self).command(spec).map_err(|error| error.to_string())?;
        Client::spawn_checked(spec, workspace, events, command, files, launch_check)
            .map(|client| Arc::new(client) as Arc<dyn LspClient>)
            .map_err(|error| error.to_string())
    }
}

/// Host LSP adapter backed by the native filesystem, environment, and process edge.
#[derive(Debug, Clone)]
pub struct HostLsp(HostCaps);

/// Shared host LSP port installed by `strop-server` on the editor.
pub fn host_port(caps: &HostCaps) -> Arc<dyn LspHostPort> {
    Arc::new(HostLsp(caps.clone()))
}

impl LspHostPort for HostLsp {
    fn xdg_path(&self) -> Option<PathBuf> {
        Some(self.0.env.config_dir()?.join("languages.toml"))
    }

    fn project_path(&self, directory: &Path) -> Option<PathBuf> {
        project_path(self.0.files, directory)
    }

    fn load_local_languages(&self, xdg: Option<&Path>, directory: &Path) -> Languages {
        load_languages_from_paths(
            self.0.files,
            xdg,
            project_path(self.0.files, directory).as_deref(),
        )
    }

    fn load_remote_languages(
        &self,
        xdg: Option<&Path>,
        project: Option<RemoteLayer<'_>>,
    ) -> Languages {
        let xdg_read = xdg.map(|path| (path, read_layer_text(self.0.files, path)));
        Languages::load_remote_layers(
            xdg_read.as_ref().map(|(path, content)| LayerText {
                path,
                content: match content {
                    Ok(text) => Ok(text.as_deref()),
                    Err(error) => Err(error.clone()),
                },
            }),
            project,
        )
    }

    fn workspace_root(&self, directory: &Path, cwd: &Path) -> PathBuf {
        workspace_root(self.0.files, directory, cwd)
    }

    fn command_status(
        &self,
        spec: &ServerSpec<'_>,
        root: &Path,
        path: Option<&OsStr>,
    ) -> CommandStatus {
        command_status(self.0.files, spec, root, path)
    }

    fn resolve_member(
        &self,
        workspace: &Path,
        project_root: &Path,
        target: &Path,
        directory: &Path,
        warm: bool,
        xdg: Option<&Path>,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<ResolvedLocalMember> {
        let project = workspace.join(project_root);
        let member = open_directory(self.0.files, &project)?;
        let relative = target
            .strip_prefix(&project)
            .map_err(|_source| denied("outside project"))?;
        let target_file = open_below(self.0.files, &member, relative, OFlags::PATH)?;
        let ty = target_file.metadata()?.file_type();
        if (warm && !ty.is_dir()) || (!warm && !ty.is_file()) {
            return Err(denied("project target changed type"));
        }
        let pin_dir = |path: &Path| match path.strip_prefix(&project) {
            Ok(rel) => open_below(self.0.files, &member, rel, OFlags::PATH | OFlags::DIRECTORY),
            Err(_) => open_directory(self.0.files, path),
        };
        let mut layer = None;
        for ancestor in directory.ancestors() {
            if cancelled() {
                return Err(denied("project generation retired"));
            }
            let dir = pin_dir(ancestor)?;
            let relative = Path::new(".strop/languages.toml");
            match open_below(
                self.0.files,
                &dir,
                relative,
                OFlags::RDONLY | OFlags::NONBLOCK,
            ) {
                Ok(file) if file.metadata()?.is_file() => {
                    let languages =
                        load_opened_project(self.0.files, xdg, &ancestor.join(relative), file);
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
                let root = workspace_root(self.0.files, &project, workspace);
                let dir = pin_dir(&root)?;
                (
                    load_languages_from_paths(self.0.files, xdg, None),
                    root,
                    dir,
                )
            }
        };
        let meta = cwd.metadata()?;
        let pin = HostPinnedProject {
            programs: self.0.programs.clone(),
            files: self.0.files,
            project: project_root.to_path_buf(),
            identity: (meta.dev(), meta.ino()),
            pinned: PinnedDirectory::new(self.0.files, &root, cwd, target, target_file)?,
        };
        pin.check(&root)?;
        Ok(ResolvedLocalMember {
            languages,
            root,
            pin: Box::new(pin),
        })
    }

    fn spawn_local(
        &self,
        spec: &ServerSpec<'_>,
        workspace: Workspace,
        events: Events,
        root: &Path,
    ) -> Result<Arc<dyn LspClient>, String> {
        let command =
            local_command(&self.0.programs, spec, root).map_err(|error| error.to_string())?;
        Client::spawn(spec, workspace, events, command, self.0.files)
            .map(|client| Arc::new(client) as Arc<dyn LspClient>)
            .map_err(|error| error.to_string())
    }

    fn spawn_remote(
        &self,
        spec: &ServerSpec<'_>,
        workspace: Workspace,
        events: Events,
        host: &ExecHost,
        root: &Path,
    ) -> Result<Arc<dyn LspClient>, String> {
        let command = crate::process::ssh_command(&self.0.programs, host, &spec.argv(), Some(root))
            .map_err(|error| error.to_string())?;
        Client::spawn(spec, workspace, events, command, self.0.files)
            .map(|client| Arc::new(client) as Arc<dyn LspClient>)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cap::ProcessEnv;
    use std::fs;
    use std::os::unix::fs::symlink;
    use strop_lsp::registry::for_extension;

    fn make_executable(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(path).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).unwrap();
    }

    #[test]
    fn an_opened_project_layer_is_read_from_the_handle() {
        let dir = tempfile::tempdir().unwrap();
        let layer = dir.path().join(".strop");
        fs::create_dir_all(&layer).unwrap();
        let path = layer.join("languages.toml");
        fs::write(
            &path,
            "[language-server.mine]\ncommand = \"mine\"\n[language.rust]\nlanguage-servers = [\"mine\"]\n",
        )
        .unwrap();
        let file = File::open(&path).unwrap();
        let loaded = load_opened_project(crate::cap::mint_host_caps().files, None, &path, file);
        let spec = for_extension(".rs", &loaded).unwrap();
        assert_eq!(spec.command, "mine");
        assert!(spec.project_executable);
        assert_eq!(loaded.project_root.as_deref(), Some(dir.path()));
    }

    #[test]
    fn the_user_layer_lives_under_the_config_directory() {
        let env = ProcessEnv {
            home: Some("/home/me".into()),
            ..ProcessEnv::default()
        };
        assert_eq!(
            HostLsp(HostCaps {
                env: Arc::new(env),
                ..crate::cap::mint_host_caps()
            })
            .xdg_path(),
            Some("/home/me/.config/strop/languages.toml".into())
        );
    }

    #[test]
    fn project_layer_discovery_walks_up() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let layer = dir.join(".strop");
        fs::create_dir_all(dir.join("src/deep")).unwrap();
        fs::create_dir_all(&layer).unwrap();
        fs::write(layer.join("languages.toml"), "").unwrap();

        let found =
            project_path(crate::cap::mint_host_caps().files, &dir.join("src/deep")).unwrap();
        assert_eq!(found, layer.join("languages.toml"));
        assert_eq!(
            project_path(crate::cap::mint_host_caps().files, dir),
            Some(found)
        );
    }

    #[test]
    fn command_status_is_a_pure_metadata_check() {
        let fixture = tempfile::tempdir().unwrap();
        let dir = fixture.path();
        let root = dir.join("root");
        let bin = dir.join("bin");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&bin).unwrap();

        fn status_for(command: &str, root: &Path, path: Option<&OsStr>) -> CommandStatus {
            let text = format!(
                "[language-server.custom]\ncommand = \"{command}\"\n\
                 \n[language.python]\nlanguage-servers = [\"custom\"]\n"
            );
            let merged = Languages::load_layers(
                None,
                Some(LayerText {
                    path: Path::new("/proj/.strop/languages.toml"),
                    content: Ok(Some(&text)),
                }),
            );
            let spec = for_extension(".py", &merged).unwrap();
            command_status(crate::cap::mint_host_caps().files, &spec, root, path)
        }

        assert_eq!(
            status_for("/nonexistent/custom-lsp", &root, None),
            CommandStatus::Unrunnable("no such file")
        );
        let tool = dir.join("tool");
        fs::write(&tool, b"#!/bin/sh\n").unwrap();
        assert_eq!(
            status_for(tool.to_str().unwrap(), &root, None),
            CommandStatus::Unrunnable("not executable")
        );
        make_executable(&tool);
        assert_eq!(
            status_for(tool.to_str().unwrap(), &root, None),
            CommandStatus::Executable
        );
        fs::create_dir_all(root.join("sub")).unwrap();
        let rel = root.join("sub/rel-lsp");
        fs::write(&rel, b"#!/bin/sh\n").unwrap();
        make_executable(&rel);
        assert_eq!(
            status_for("sub/rel-lsp", &root, None),
            CommandStatus::Executable
        );
        let onpath = bin.join("onpath-lsp");
        fs::write(&onpath, b"#!/bin/sh\n").unwrap();
        make_executable(&onpath);
        assert_eq!(
            status_for("onpath-lsp", &root, Some(bin.as_os_str())),
            CommandStatus::Executable
        );
        assert_eq!(
            status_for("nowhere-lsp", &root, Some(bin.as_os_str())),
            CommandStatus::Unrunnable("not found on PATH")
        );
        assert_eq!(
            status_for("onpath-lsp", &root, None),
            CommandStatus::Unrunnable("not found on PATH")
        );
        let incwd = root.join("incwd-lsp");
        fs::write(&incwd, b"#!/bin/sh\n").unwrap();
        make_executable(&incwd);
        assert_eq!(
            status_for("incwd-lsp", &root, Some(OsStr::new(""))),
            CommandStatus::Executable
        );
    }

    #[test]
    fn root_walks_to_git() {
        let fixture = tempfile::tempdir().unwrap();
        let outer = fixture.path();
        let inner = outer.join("nested");
        fs::create_dir_all(inner.join("src/deep")).unwrap();
        fs::create_dir_all(outer.join(".git")).unwrap();
        fs::write(inner.join(".git"), "gitdir: elsewhere\n").unwrap();
        assert_eq!(
            workspace_root(
                crate::cap::mint_host_caps().files,
                &inner.join("src/deep"),
                outer
            ),
            inner
        );
        assert_eq!(
            workspace_root(crate::cap::mint_host_caps().files, &inner, outer),
            inner
        );
    }

    #[test]
    fn root_without_repository_follows_the_file_not_cwd() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("source/deep");
        let cwd = fixture.path().join("unrelated");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&cwd).unwrap();
        assert_eq!(
            workspace_root(crate::cap::mint_host_caps().files, &source, &cwd),
            source
        );
        assert_eq!(
            workspace_root(
                crate::cap::mint_host_caps().files,
                Path::new("source/deep"),
                fixture.path()
            ),
            source
        );
    }

    #[test]
    fn root_keeps_the_documents_symlink_namespace() {
        let fixture = tempfile::tempdir().unwrap();
        let physical = fixture.path().join("physical");
        let alias = fixture.path().join("alias");
        fs::create_dir_all(&physical).unwrap();
        symlink(&physical, &alias).unwrap();
        let document = alias.join("new.c");
        let root = workspace_root(crate::cap::mint_host_caps().files, &alias, &physical);
        assert_eq!(root, alias);
        assert!(document.starts_with(root));
    }

    #[test]
    fn command_rechecks_the_native_directory_at_actual_exec() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir_all(root.join("member/src")).unwrap();
        fs::write(root.join("member/Cargo.toml"), "").unwrap();
        let member_dir = root.join("member");
        let member = open_directory(crate::cap::mint_host_caps().files, &member_dir).unwrap();
        let target = open_below(
            crate::cap::mint_host_caps().files,
            &member,
            Path::new("."),
            OFlags::PATH,
        )
        .unwrap();
        let meta = member.metadata().unwrap();
        let pin = HostPinnedProject {
            programs: crate::cap::mint_host_caps().programs,
            files: crate::cap::mint_host_caps().files,
            project: PathBuf::from("member"),
            identity: (meta.dev(), meta.ino()),
            pinned: PinnedDirectory::new(
                crate::cap::mint_host_caps().files,
                &member_dir,
                member,
                &member_dir,
                target,
            )
            .unwrap(),
        };
        let spec = ServerSpec {
            name: "pwd",
            command: "/bin/pwd",
            args: &[],
            init_options: None,
            project_executable: false,
            install_hint: None,
        };
        let mut command = pin.command(&spec).unwrap();
        let output = command.output().unwrap();
        assert!(output.status.success());
        assert_eq!(
            output.stdout,
            format!("{}\n", member_dir.display()).as_bytes()
        );
        fs::rename(&member_dir, root.join("former")).unwrap();
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), &member_dir).unwrap();
        assert!(
            command.output().is_err(),
            "substituted directory must not execute"
        );
    }
}
