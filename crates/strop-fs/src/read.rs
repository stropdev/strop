//! The read port: a file's text enters the editor through [`read`], with
//! the observation of the descriptor it came from (`docs/specs/fs.md`).
//! Everything runs on a job, never on input or render.
use crate::context::ExecutionContext;
use crate::observation::{metadata, open_read};
use crate::{failure, io_failure};
use std::path::{Path, PathBuf};
use strop_core::worker::CancelToken;
use strop_workspace::operation::{FsFailure, FsFailureKind};
use strop_workspace::{EntryKind, Observation, ResourceLocation};

/// Where a read may land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// A path the user named.
    Anywhere,
    /// A path the editor produced (a search hit, a replace plan): the
    /// resolved file must be under this root.
    Within(ResourceLocation),
}

/// What every read passes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// A longer file is refused: checked on the open descriptor, enforced
    /// while reading, so a file that grows during the read is still refused.
    pub max_bytes: u64,
    pub scope: Scope,
}

impl Limits {
    /// A document the user opens. No size limit is decided yet (`fs.md`).
    pub const DOCUMENT: Self = Self {
        max_bytes: u64::MAX,
        scope: Scope::Anywhere,
    };
    /// A preview reads at most 512 KiB.
    pub const PREVIEW: Self = Self {
        max_bytes: 512 * 1024,
        scope: Scope::Anywhere,
    };
}

/// A whole file, as text, with the evidence it came from.
#[derive(Debug, Clone)]
pub struct Read {
    pub rope: ropey::Rope,
    /// Of the descriptor the text was read from, taken before the first
    /// byte and again after the last: the two agree or the read is `Busy`.
    pub observation: Observation,
    /// The path with its links resolved: the file's identity.
    pub canonical: PathBuf,
}

/// Bytes read from the file per system call while a rope is built.
const READ_BUFFER: usize = 1 << 20;

/// Stops at the owner's cancellation and at the size limit, wherever the
/// file's growth put it.
struct Guarded<'a, R> {
    inner: R,
    token: &'a CancelToken,
    remaining: u64,
    over: bool,
}

impl<R: std::io::Read> std::io::Read for Guarded<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.token.is_cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        // one byte past the limit is enough to know the file is over it
        let allowed = self.remaining.saturating_add(1);
        let want = usize::try_from(allowed).map_or(buf.len(), |allowed| allowed.min(buf.len()));
        let Some(window) = buf.get_mut(..want) else {
            return Ok(0);
        };
        let read = self.inner.read(window)?;
        let count = u64::try_from(read).unwrap_or(u64::MAX);
        if count > self.remaining {
            self.over = true;
            return Err(std::io::Error::other("file is over its size limit"));
        }
        self.remaining = self.remaining.saturating_sub(count);
        Ok(read)
    }
}

/// Read `location` whole. `Ok(None)`: nothing is there; the caller decides
/// what that means. A link that does not resolve, a folder, a device, a
/// file outside the scope or over the limit, text that is not UTF-8 and a
/// file that changed while it was read are each a typed refusal.
pub fn read(
    context: &ExecutionContext,
    location: &ResourceLocation,
    limits: Limits,
    token: &CancelToken,
) -> Result<Option<Read>, FsFailure> {
    read_with(context, location, limits, token, || {})
}

/// `read`, with a seam for tests: `opened` runs once the descriptor is open
/// and observed, before the first byte is read.
fn read_with(
    context: &ExecutionContext,
    location: &ResourceLocation,
    limits: Limits,
    token: &CancelToken,
    opened: impl FnOnce(),
) -> Result<Option<Read>, FsFailure> {
    context.admit(location)?;
    cancelled(token)?;
    if !location.path.is_absolute() {
        return Err(failure(
            FsFailureKind::InvalidPath,
            "read scope must be absolute",
        ));
    }
    let Some(canonical) = resolve(&location.path)? else {
        return Ok(None);
    };
    if let Scope::Within(root) = &limits.scope {
        context.admit(root)?;
        let root = std::fs::canonicalize(&root.path).map_err(io_failure)?;
        if !canonical.starts_with(&root) {
            return Err(failure(
                FsFailureKind::Unsupported,
                "the file is outside the scope it may be read from",
            ));
        }
    }
    let file = match open_read(&canonical) {
        Ok(file) => file,
        Err(error) if error.kind == FsFailureKind::Conflict => return Ok(None),
        Err(error) => return Err(error),
    };
    let before = metadata(&file.metadata().map_err(io_failure)?);
    match before.kind {
        EntryKind::File => {}
        EntryKind::Directory => {
            return Err(failure(
                FsFailureKind::Unsupported,
                "a directory is listed, never read",
            ))
        }
        EntryKind::SymbolicLink
        | EntryKind::Fifo
        | EntryKind::Socket
        | EntryKind::BlockDevice
        | EntryKind::CharacterDevice
        | EntryKind::Unknown => {
            return Err(failure(
                FsFailureKind::Unsupported,
                "only regular files and directories can be opened",
            ))
        }
    }
    if before.size.is_some_and(|size| size > limits.max_bytes) {
        return Err(too_large(limits.max_bytes));
    }
    opened();
    let mut guarded = Guarded {
        inner: std::io::BufReader::with_capacity(READ_BUFFER, &file),
        token,
        remaining: limits.max_bytes,
        over: false,
    };
    let rope = ropey::Rope::from_reader(&mut guarded).map_err(|error| {
        if token.is_cancelled() {
            failure(FsFailureKind::Cancelled, "cancelled")
        } else if guarded.over {
            too_large(limits.max_bytes)
        } else if error.kind() == std::io::ErrorKind::InvalidData {
            failure(FsFailureKind::Unsupported, error.to_string())
        } else {
            io_failure(error)
        }
    })?;
    cancelled(token)?;
    let after = metadata(&file.metadata().map_err(io_failure)?);
    // What a writer changes: the object, its size and its modification time.
    // Unlinking the path (a replace) changes the link count and ctime of the
    // file we hold, and its bytes are still the ones we read.
    if (after.identity, after.size, after.modified)
        != (before.identity, before.size, before.modified)
    {
        return Err(failure(
            FsFailureKind::Busy,
            "the file changed while it was read",
        ));
    }
    Ok(Some(Read {
        rope,
        observation: before,
        canonical,
    }))
}

/// The path with its links resolved; `None` when nothing is there. A link
/// that does not resolve is refused, not a new file.
fn resolve(path: &Path) -> Result<Option<PathBuf>, FsFailure> {
    match std::fs::canonicalize(path) {
        Ok(canonical) => Ok(Some(canonical)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match std::fs::symlink_metadata(path) {
                Ok(_) => Err(failure(
                    FsFailureKind::Conflict,
                    "symlink target is unavailable; no new-file fallback",
                )),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(io_failure(error)),
            }
        }
        Err(error) => Err(io_failure(error)),
    }
}

fn too_large(limit: u64) -> FsFailure {
    failure(
        FsFailureKind::Unsupported,
        format!("the file is larger than the {limit}-byte limit"),
    )
}

fn cancelled(token: &CancelToken) -> Result<(), FsFailure> {
    if token.is_cancelled() {
        return Err(failure(FsFailureKind::Cancelled, "cancelled"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn local(path: &Path) -> ResourceLocation {
        ResourceLocation::local(path.to_path_buf())
    }

    fn run(path: &Path, limits: Limits) -> Result<Option<Read>, FsFailure> {
        let (token, _handle) = CancelToken::standalone();
        read(&ExecutionContext::native(), &local(path), limits, &token)
    }

    fn kind(result: Result<Option<Read>, FsFailure>) -> FsFailureKind {
        result.map(|_| ()).unwrap_err().kind
    }

    #[test]
    fn a_read_returns_the_text_the_descriptors_observation_and_the_resolved_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "one\ntwo\n").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let read = run(&link, Limits::DOCUMENT).unwrap().unwrap();
        assert_eq!(read.rope, "one\ntwo\n");
        assert_eq!(read.canonical, std::fs::canonicalize(&file).unwrap());
        assert_eq!(read.observation.size, Some(8));
        assert_eq!(
            read.observation,
            metadata(&std::fs::metadata(&file).unwrap())
        );
    }

    #[test]
    fn nothing_there_is_none_and_a_broken_link_is_a_refusal_not_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(run(&dir.path().join("absent"), Limits::DOCUMENT)
            .unwrap()
            .is_none());
        assert!(run(&dir.path().join("no/such/parent"), Limits::DOCUMENT)
            .unwrap()
            .is_none());
        let link = dir.path().join("dangling");
        std::os::unix::fs::symlink(dir.path().join("absent"), &link).unwrap();
        assert_eq!(kind(run(&link, Limits::DOCUMENT)), FsFailureKind::Conflict);
    }

    #[test]
    fn a_folder_a_pipe_relative_path_and_foreign_namespace_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            kind(run(dir.path(), Limits::DOCUMENT)),
            FsFailureKind::Unsupported
        );
        let fifo = dir.path().join("fifo");
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &fifo,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
            0,
        )
        .unwrap();
        assert_eq!(
            kind(run(&fifo, Limits::DOCUMENT)),
            FsFailureKind::Unsupported
        );
        assert_eq!(
            kind(run(Path::new("relative.txt"), Limits::DOCUMENT)),
            FsFailureKind::InvalidPath
        );
    }

    #[test]
    fn text_that_is_not_utf8_is_refused_without_a_rope() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("binary");
        std::fs::write(&file, b"text\n\xff").unwrap();
        assert_eq!(
            kind(run(&file, Limits::DOCUMENT)),
            FsFailureKind::Unsupported
        );
    }

    #[test]
    fn a_cancelled_read_returns_no_rope() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "text\n").unwrap();
        let (token, handle) = CancelToken::standalone();
        handle.cancel(strop_core::worker::CancelReason::OwnerClosed);
        let result = read(
            &ExecutionContext::native(),
            &local(&file),
            Limits::DOCUMENT,
            &token,
        );
        assert_eq!(kind(result), FsFailureKind::Cancelled);
    }

    #[test]
    fn a_file_over_the_limit_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("big");
        std::fs::write(&file, vec![b'x'; 600 * 1024]).unwrap();
        assert_eq!(
            kind(run(&file, Limits::PREVIEW)),
            FsFailureKind::Unsupported
        );
        std::fs::write(&file, vec![b'x'; 512 * 1024]).unwrap();
        assert!(
            run(&file, Limits::PREVIEW).unwrap().is_some(),
            "at the limit"
        );
    }

    #[test]
    fn a_file_that_grows_past_the_limit_while_it_is_read_is_still_refused() {
        // the descriptor said 4 bytes; the stream delivers more
        let (token, _handle) = CancelToken::standalone();
        let mut guarded = Guarded {
            inner: std::io::Cursor::new(vec![b'x'; 4096]),
            token: &token,
            remaining: 4,
            over: false,
        };
        let mut sink = Vec::new();
        assert!(std::io::copy(&mut guarded, &mut sink).is_err());
        assert!(guarded.over);
        assert!(sink.len() <= 4, "nothing past the limit is accepted");
    }

    #[test]
    fn replacing_the_path_after_the_open_reads_the_file_that_was_opened() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "the original\n").unwrap();
        let original = std::fs::metadata(&file).unwrap();
        let (token, _handle) = CancelToken::standalone();
        let read = read_with(
            &ExecutionContext::native(),
            &local(&file),
            Limits::DOCUMENT,
            &token,
            || {
                let other = dir.path().join("other");
                std::fs::write(&other, "the replacement, longer\n").unwrap();
                std::fs::rename(&other, &file).unwrap();
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(read.rope, "the original\n", "the text of the observed file");
        assert_eq!(read.observation, metadata(&original));
    }

    #[test]
    fn writing_to_the_file_during_the_read_is_busy() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "text\n").unwrap();
        let (token, _handle) = CancelToken::standalone();
        let result = read_with(
            &ExecutionContext::native(),
            &local(&file),
            Limits::DOCUMENT,
            &token,
            || {
                let mut append = std::fs::OpenOptions::new()
                    .append(true)
                    .open(&file)
                    .unwrap();
                append.write_all(b"more\n").unwrap();
            },
        );
        assert_eq!(kind(result), FsFailureKind::Busy);
    }

    #[test]
    fn a_scoped_read_resolves_before_it_checks_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("inside.txt"), "inside\n").unwrap();
        let secret = dir.path().join("secret.txt");
        std::fs::write(&secret, "outside\n").unwrap();
        std::os::unix::fs::symlink(&secret, root.join("escape.txt")).unwrap();
        let scoped = Limits {
            max_bytes: u64::MAX,
            scope: Scope::Within(local(&root)),
        };
        assert!(run(&root.join("inside.txt"), scoped.clone())
            .unwrap()
            .is_some());
        assert_eq!(
            kind(run(&root.join("escape.txt"), scoped)),
            FsFailureKind::Unsupported,
            "a link under the root that points outside is outside"
        );
    }
}
