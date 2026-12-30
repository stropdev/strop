//! The read port: a file's text enters the editor through [`read`], with
//! the observation of the descriptor it came from (`docs/specs/fs.md`).
//! Everything runs on a job, never on input or render.
use crate::cap::LocalFs;
use crate::fs::context::ExecutionContext;
use crate::fs::observation::{metadata, open_read};
use crate::fs::{failure, io_failure};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use strop_core::fs::{Limits, Read, Scope};
use strop_core::shutdown::send_or_shutdown;
use strop_core::worker::{CancelToken, FailureKind, Outcome};
use strop_core::workspace::operation::{FsFailure, FsFailureKind};
use strop_core::workspace::{EntryKind, ResourceLocation};

/// Bytes read from the file per system call while a rope is built.
const READ_BUFFER: usize = 1 << 20;
/// Below a few reads there is too little work to overlap with starting a worker.
const PARALLEL_DIGEST_BYTES: u64 = 4 << 20;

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
    let files = context.files();
    context.admit(location)?;
    cancelled(token)?;
    if !location.path.is_absolute() {
        return Err(failure(
            FsFailureKind::InvalidPath,
            "read scope must be absolute",
        ));
    }
    let Some(canonical) = resolve(files, &location.path)? else {
        return Ok(None);
    };
    if let Scope::Within(root) = &limits.scope {
        context.admit(root)?;
        let root = files.canonicalize(&root.path).map_err(io_failure)?;
        if !canonical.starts_with(&root) {
            return Err(failure(
                FsFailureKind::Unsupported,
                "the file is outside the scope it may be read from",
            ));
        }
    }
    let file = match open_read(files, &canonical) {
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
    let (rope, digest) = read_and_digest(&file, before.size, limits.max_bytes, token)?;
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
        observation: strop_core::workspace::Observation {
            digest: Some(digest),
            ..before
        },
        rope,
        canonical,
    }))
}

fn digest_inline(size: Option<u64>) -> bool {
    size.is_none_or(|size| size < PARALLEL_DIGEST_BYTES)
}

/// Build the rope and the save baseline from one descriptor stream. For a large
/// document overlap SHA-256 with rope construction instead of walking the entire
/// rope again. The scope joins the hasher even if decoding or the read fails.
fn read_and_digest(
    file: &std::fs::File,
    size: Option<u64>,
    max_bytes: u64,
    token: &CancelToken,
) -> Result<(ropey::Rope, [u8; 32]), FsFailure> {
    if digest_inline(size) {
        let rope = read_rope(file, max_bytes, token)?;
        let digest = digest_rope(&rope, token)?;
        return Ok((rope, digest));
    }
    std::thread::scope(|scope| {
        let (send, chunks) = mpsc::sync_channel::<Box<[u8]>>(1);
        let (finish, done) = mpsc::sync_channel(1);
        let _handle = crate::worker::spawn_scoped(
            scope,
            "file-digest",
            move |outcome| {
                send_or_shutdown(&finish, outcome);
            },
            move |_| {
                let mut hash = Sha256::new();
                for chunk in chunks {
                    if token.is_cancelled() {
                        return Outcome::Cancelled(strop_core::worker::CancelReason::OwnerClosed);
                    }
                    hash.update(chunk);
                }
                Outcome::Success(hash.finalize().into())
            },
        );
        let reader = DigestReader {
            file,
            send: Some(send),
        };
        let rope = read_rope(reader, max_bytes, token)?;
        let outcome = done
            .recv()
            .map_err(|error| failure(FsFailureKind::Io, error.to_string()))?;
        let digest = finish_digest(outcome, &rope, token)?;
        Ok((rope, digest))
    })
}

fn finish_digest(
    outcome: Outcome<[u8; 32]>,
    rope: &ropey::Rope,
    token: &CancelToken,
) -> Result<[u8; 32], FsFailure> {
    match outcome {
        Outcome::Success(digest) => Ok(digest),
        // A worker is an optimisation, not a condition for opening a file.
        Outcome::Failed { failure, .. } if failure.kind == FailureKind::ThreadStart => {
            digest_rope(rope, token)
        }
        Outcome::Failed { failure: error, .. } => Err(failure(FsFailureKind::Io, error.message)),
        Outcome::Cancelled(_) => Err(failure(FsFailureKind::Cancelled, "cancelled")),
    }
}

/// Tee whole refills below the BufReader, not Ropey's much smaller reads.
struct DigestReader<'a> {
    file: &'a std::fs::File,
    send: Option<mpsc::SyncSender<Box<[u8]>>>,
}

impl std::io::Read for DigestReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let count = self.file.read(buf)?;
        if let Some(send) = &self.send {
            let bytes = buf.get(..count).ok_or_else(|| {
                std::io::Error::other("file read reported more bytes than requested")
            })?;
            if !bytes.is_empty() && send.send(bytes.into()).is_err() {
                // The worker's terminal outcome reports why it stopped.
                self.send = None;
            }
        }
        Ok(count)
    }
}

fn digest_rope(rope: &ropey::Rope, token: &CancelToken) -> Result<[u8; 32], FsFailure> {
    let mut hash = Sha256::new();
    for chunk in rope.chunks() {
        cancelled(token)?;
        hash.update(chunk.as_bytes());
    }
    Ok(hash.finalize().into())
}

fn read_rope(
    reader: impl std::io::Read,
    max_bytes: u64,
    token: &CancelToken,
) -> Result<ropey::Rope, FsFailure> {
    let mut guarded = Guarded {
        inner: std::io::BufReader::with_capacity(READ_BUFFER, reader),
        token,
        remaining: max_bytes,
        over: false,
    };
    ropey::Rope::from_reader(&mut guarded).map_err(|error| {
        if token.is_cancelled() {
            failure(FsFailureKind::Cancelled, "cancelled")
        } else if guarded.over {
            too_large(max_bytes)
        } else if error.kind() == std::io::ErrorKind::InvalidData {
            failure(FsFailureKind::Unsupported, error.to_string())
        } else {
            io_failure(error)
        }
    })
}

/// The path with its links resolved; `None` when nothing is there. A link
/// that does not resolve is refused, not a new file.
fn resolve(files: LocalFs, path: &Path) -> Result<Option<PathBuf>, FsFailure> {
    match files.canonicalize(path) {
        Ok(canonical) => Ok(Some(canonical)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match files.symlink_metadata(path) {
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
    use std::io::{Read as _, Seek, Write};
    use strop_core::workspace::Observation;

    const MIB: usize = 1 << 20;

    fn local(path: &Path) -> ResourceLocation {
        ResourceLocation::local(path.to_path_buf())
    }

    fn run(path: &Path, limits: Limits) -> Result<Option<Read>, FsFailure> {
        let (token, _handle) = CancelToken::standalone();
        read(
            &ExecutionContext::native(&crate::cap::mint_host_caps()),
            &local(path),
            limits,
            &token,
        )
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
            Observation {
                digest: Some(sha2::Sha256::digest(b"one\ntwo\n").into()),
                ..metadata(&std::fs::metadata(&file).unwrap())
            },
            "the observation carries the digest of the bytes read"
        );
    }

    #[test]
    fn only_files_of_at_least_four_mib_use_a_digest_worker() {
        let threshold = 4 * MIB as u64;
        assert!(digest_inline(None));
        assert!(digest_inline(Some(threshold - 1)));
        assert!(!digest_inline(Some(threshold)));
        assert!(!digest_inline(Some(threshold + 1)));
    }

    #[test]
    fn only_a_worker_that_cannot_start_falls_back_to_hashing_the_rope() {
        let (token, _handle) = CancelToken::standalone();
        let rope = ropey::Rope::from_str("original\n");
        let finish = |outcome| finish_digest(outcome, &rope, &token);
        let expected: [u8; 32] = Sha256::digest(b"original\n").into();
        assert_eq!(
            finish(Outcome::failed(FailureKind::ThreadStart, "no thread")).unwrap(),
            expected
        );
        let error = finish(Outcome::failed(FailureKind::Panic, "worker panicked")).unwrap_err();
        assert_eq!(error.kind, FsFailureKind::Io);
        assert_eq!(error.detail, "worker panicked");
        assert_eq!(
            finish(Outcome::Cancelled(
                strop_core::worker::CancelReason::OwnerClosed
            ))
            .unwrap_err()
            .kind,
            FsFailureKind::Cancelled
        );
    }

    #[test]
    fn digest_reader_reports_a_short_refill_then_eof_without_sending_padding() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"abc").unwrap();
        file.rewind().unwrap();
        let (send, chunks) = mpsc::sync_channel(2);
        let mut reader = DigestReader {
            file: &file,
            send: Some(send),
        };
        let mut buf = [0; 8];
        assert_eq!(reader.read(&mut buf).unwrap(), 3);
        assert_eq!(chunks.try_recv().unwrap().as_ref(), b"abc");
        assert_eq!(reader.read(&mut buf).unwrap(), 0);
        assert_eq!(chunks.try_recv(), Err(mpsc::TryRecvError::Empty));
    }

    #[test]
    fn a_large_read_hashes_the_exact_stream_across_refills() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.txt");
        // A split codepoint, distinct blocks and a short final read.
        let mut text = "a".repeat(MIB - 1);
        text.push_str("🙂\r\n");
        for ch in ["b", "c", "d"] {
            text.push_str(&ch.repeat(MIB));
        }
        text.push_str("last line");
        std::fs::write(&path, &text).unwrap();
        let limits = Limits {
            max_bytes: text.len() as u64,
            scope: Scope::Anywhere,
        };
        let read = run(&path, limits).unwrap().unwrap();
        assert!(read.rope == text.as_str());
        assert_eq!(
            read.observation.digest,
            Some(Sha256::digest(text.as_bytes()).into())
        );
    }

    #[test]
    fn a_large_read_refuses_invalid_utf8_even_after_valid_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.txt");
        let mut bytes = vec![b'a'; 4 * MIB];
        bytes[MIB + 1] = 0xff;
        let limits = Limits {
            max_bytes: bytes.len() as u64,
            scope: Scope::Anywhere,
        };
        std::fs::write(&path, bytes).unwrap();
        let error = run(&path, limits).unwrap_err();
        assert_eq!(error.kind, FsFailureKind::Unsupported);
        assert!(error.detail.contains("UTF-8"));
    }

    #[test]
    fn cancelling_a_large_read_after_open_returns_no_rope() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.txt");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(PARALLEL_DIGEST_BYTES)
            .unwrap();
        let (token, handle) = CancelToken::standalone();
        let result = read_with(
            &ExecutionContext::native(&crate::cap::mint_host_caps()),
            &local(&path),
            Limits::DOCUMENT,
            &token,
            || handle.cancel(strop_core::worker::CancelReason::OwnerClosed),
        );
        assert_eq!(kind(result), FsFailureKind::Cancelled);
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
            &ExecutionContext::native(&crate::cap::mint_host_caps()),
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
            &ExecutionContext::native(&crate::cap::mint_host_caps()),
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
        assert_eq!(
            read.observation,
            Observation {
                digest: Some(sha2::Sha256::digest(b"the original\n").into()),
                ..metadata(&original)
            }
        );
    }

    #[test]
    fn writing_to_the_file_during_the_read_is_busy() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "text\n").unwrap();
        let (token, _handle) = CancelToken::standalone();
        let result = read_with(
            &ExecutionContext::native(&crate::cap::mint_host_caps()),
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
