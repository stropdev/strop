# The file port

## Purpose

A file's content enters the editor through one function and leaves it through one function. `read` returns the text together with an observation of the file it came from. `store` writes a frozen text and refuses when the file is no longer the one that was observed. Everything else that touches a user's files is on a short list of exceptions.

## Code

| Layer | Target | Today |
|---|---|---|
| foundation | `strop-workspace`: `ResourceLocation`, `Observation`, the operation and receipt types | the same (`operation.rs`, `directory.rs:162`) |
| service model | `strop-fs`: `Limits`, `Read`, `StorePlan`, `Receipt`, the `Fs` trait, planning and verification | planning, execution and verification in one crate |
| service I/O | the `strop-fs` I/O crate (#532): the reads, the staged write, the rename | `strop-fs/src/local/`, and `LocalFs` in the engine (`editor/namespace/local.rs`) |
| engine | `Job::Fs` effects ([scheduler.md](scheduler.md)); `Buffer::from_read` takes the observation as evidence | `io/open.rs`, `io/save.rs`, `notify/subscribe.rs` call `LocalFs` on worker threads |

## Interface

```rust
// strop-fs
pub struct Limits {
    pub max_bytes: u64,        // a longer file is refused; checked on the descriptor, enforced while reading
    pub scope: Scope,
}
pub enum Scope {
    Anywhere,                  // a path the user named
    Within(ResourceLocation),  // a path the editor produced (a search hit, a replace plan): must resolve under this root
}

pub struct Read {
    pub rope: ropey::Rope,         // the whole file, UTF-8
    pub observation: Observation,  // of the descriptor the text was read from
    pub canonical: PathBuf,        // the path with links resolved: the file's identity for "is it already open"
}

pub struct StorePlan {
    pub destination: ResourceLocation,
    pub text: ropey::Rope,         // frozen: the buffer's text at the revision being saved
    pub baseline: Baseline,
    pub force: bool,               // `:w!`
}
pub enum Baseline {
    Observed(Observation),         // what `read`, or the last committed store, returned
    Absent,                        // the editor knows nothing was there
    NewName,                       // save-as: an occupied name is a conflict
}
pub enum Receipt {
    Committed { after: Observation, digest: [u8; 32] },   // digest of the bytes now in the file
    Refused(FsFailure),                                   // nothing was changed
    Cancelled,                                            // nothing was changed
    Unconfirmed { detail: String, evidence: StepReceipt } // may have been written; verify before writing again
}

pub trait Fs: Send {
    /// `Ok(None)`: nothing is at the location. The caller decides what that means.
    fn read(&self, location: &ResourceLocation, limits: Limits, cancel: &CancelToken)
        -> Result<Option<Read>, FsFailure>;
    fn store(&self, plan: StorePlan, cancel: &CancelToken) -> Receipt;
    fn verify(&self, evidence: &StepReceipt, cancel: &CancelToken) -> Result<VerifiedOutcome, FsFailure>;
}
```

The engine never calls `Fs`. It returns `Job::Fs(Request::Read { .. })` with class `Read` or `Job::Fs(Request::Store(plan))` with class `Write`, and the scheduler calls the port on a worker. Listing a folder, observing paths and the file operations of the folder view (create, rename, copy, trash, remove, restore: `strop_fs::batch`) are requests of the same port and keep today's types.

## Rules

**Local watch batches.** Every batch drains at least one hint, even if `NotifyConfig.max_hints_per_event` was set to zero (the minimum is one). Metadata-only changes invalidate the watched file too. Checked by `strop-fs-io`’s `metadata_changes_drain_in_nonempty_batches`.

**Admission of a location.** In this order, each a typed refusal:

1. The location's filesystem is the port's own (`ExecutionContext::admit`, `strop-fs/src/context.rs:84`). A remote path never aliases a local path with the same bytes.
2. The path is absolute.
3. The final name is resolved once. A link that resolves is read as its target, and the target's path is the identity. A link that does not resolve is refused; it is not a new file.
4. With `Scope::Within(root)`, the resolved path is under `root`.
5. What is there is a regular file. A folder is listed, never read; a device, socket or pipe is refused.

A store never follows a link at the final name (`O_NOFOLLOW`, `strop-fs/src/local/store.rs:46-51`). A plain `:w` writes the resolved path the document was read from; save-as writes the name as given.

**Limits.** Every read passes a limit. A preview reads at most 512 KiB (`picker/preview.rs:563`). The size is checked on the open descriptor and enforced while reading, so a file that grows during the read is still refused. **today:** a document read has no limit (`namespace/local.rs:104-137`); `Limits::DOCUMENT` is `u64::MAX` until a limit is decided, and this spec does not decide it.

**What an observation is.** `strop_workspace::Observation`: kind, object identity (device and inode), size, modification and change times, permissions. It is taken from the descriptor the text is read from, before the first byte, and taken again after the last; if the two differ the read is refused as `Busy`. So the text and the observation describe the same file at the same time. Whether the buffer is writable is the observation's permission bits and nothing else.

**A read is all or nothing.** Text that is not UTF-8 is refused; no lossy text is returned. A cancelled read returns no rope.

**When a store is refused because the file changed.** The store opens the destination by descriptor and compares it with the baseline before it writes:

| Baseline | Refused with `Conflict` when |
|---|---|
| `Observed(o)` | the destination is gone, or its object identity or its modification time differs from `o` |
| `Absent` | something is there |
| `NewName` | something is there |

`force` overrides these three and nothing else: missing parents, a hard-linked or linked destination, a folder and a permission failure still refuse. **today:** a document save passes only the modification time; the identity check exists in the store and a document save does not use it (`io/save.rs:429-431`).

**How a store writes.** The text goes to a private file beside the destination, held by descriptor; it is synced, given the destination's metadata, and renamed over the destination; the folder is synced. A reader sees the old file or the new one. If the destination changes while the private file is being written, the store refuses and does not overwrite it.

**Exactly one receipt.** `Committed` only when the bytes in the file are the plan's bytes: the receipt's digest equals the digest of the frozen text (`io/save.rs:466-471`). The buffer's baseline becomes `after`, and the buffer is clean if it is still at the saved revision. `Unconfirmed` means the rename may or may not have happened: the editor does not write that file again until `verify` has said `Unchanged` or `Committed`.

**Watcher ordering.** A watcher read that finishes before the document's outstanding store receipt cannot publish over that save. Reobserve once after settlement, including failure: a clean `:wq` must not mistake its own rename for a newer edit, and a real external change must still be detected. Tested in `editor/notify/tests.rs` (#1085).

**A store is a `Write` job.** A cancel is honoured before the rename and never after it; shutdown waits for its receipt ([scheduler.md](scheduler.md)).

**Exceptions.** These read file content without the port. The list is closed; the test of #494 holds it.

| Reader | Where | Why |
|---|---|---|
| Git: worktree and object reads | `strop-git/src/revision.rs:43`, `status.rs:377`, `graph.rs:102` | Git's own view; the result is a diff or a status, never a document's text. In the Git I/O crate |
| Search: grep and the symbol scan | `strop-picker-io/src/grep/disk.rs`, `src/symbols.rs` | the walk reads many files through the searcher; a hit is a row, and opening it goes through the port. In the search I/O crate |
| Language-server context lines | `strop-lsp-io/src/client/wire.rs:201` | bounded by file count and size; the result is a label |
| A language server's pinned directory | `strop-host/src/process/pin.rs` | opened with `O_PATH` to compare identity; the handle cannot read content |
| Private state: configuration and language settings | `strop-server/src/config.rs`, `strop-host/src/lsp/host.rs` | not a user's file content; session, trust, recent, remotes, and recovery drafts now go through `LocalFsPort` (#500) |
| The binary's own inputs: a tape, a script, an update archive | `strop/src/lib.rs`, `strop-server/src/replay.rs`, `strop/src/update.rs` | read before or outside a session |
| Developer benchmarks | `strop-server/src/bench.rs`, `bench/{felt,status,open_file}.rs` | the benchmark's own reports, process statistics and fixtures, not user documents |

Writers have no exception: Git discard goes through the store (#456), and the second writer in `strop-core` is deleted (#493).

## Invariants

| ID | Statement | Held by |
|---|---|---|
| `FS-1` | No code outside the port and the exceptions above opens a user's file for reading | `test`: `strop-fs-io/tests/read_sites.rs::only_the_port_and_its_listed_exceptions_open_a_file_for_reading` (the allowlist; an entry that no longer reads fails too) |
| `FS-2` | The observation returned by a read is of the descriptor the text came from, and the file did not change during the read | `test`: `strop-fs/src/read.rs::replacing_the_path_after_the_open_reads_the_file_that_was_opened`, `::writing_to_the_file_during_the_read_is_busy` |
| `FS-3` | A read returns the file byte for byte, or nothing: text that is not UTF-8, a broken link and a cancelled read return no rope | `test`: `editor/io/local_tests.rs::a_file_larger_than_one_read_opens_byte_for_byte`, `::a_file_that_is_not_utf8_is_refused_and_the_buffer_kept`, `::a_broken_symlink_is_a_typed_failure_not_a_new_file`, `::a_cancelled_read_stops_without_a_rope` |
| `FS-4` | A read over its limit is refused, also when the file grows while it is read | `test`: `strop-fs/src/read.rs::a_file_over_the_limit_is_refused`, `::a_file_that_grows_past_the_limit_while_it_is_read_is_still_refused` |
| `FS-5` | A read with `Scope::Within(root)` never returns a file outside `root`, through a link or otherwise | `test`: `strop-fs/src/read.rs::a_scoped_read_resolves_before_it_checks_the_root` |
| `FS-6` | A store whose destination no longer matches its baseline changes nothing and reports `Conflict`; `force` overwrites | `test`: `strop-fs/src/tests/store.rs::store_refuses_a_moved_baseline_and_force_overwrites`, `::protected_store_refuses_replaced_inode_with_identical_content_and_mtime`, `::store_save_as_refuses_an_occupied_name_unless_forced`; `editor/io/store_tests.rs::save_conflict_on_a_moved_baseline_and_force_overwrites` |
| `FS-7` | A store is atomic for a reader and keeps the destination's permissions; a failure before the rename leaves the original | `test`: `tests/store.rs::store_commits_preserving_permissions_and_publishes_a_witness`, `::failed_rename_keeps_original_and_private_stage_until_explicit_verification`, `::third_party_write_during_private_stage_refuses_without_overwriting_it` |
| `FS-8` | A store never writes through a link at the final name, and a planted link can't redirect its private file | `test`: `tests/store.rs::store_refuses_missing_parents_hardlinks_links_and_directories`, `::predictable_staging_symlink_cannot_redirect_a_store`; `adversarial.rs::symlinked_ancestors_resolve_but_the_final_entry_is_never_followed` |
| `FS-9` | A store returns exactly one receipt, and `Committed` only when the file holds the plan's bytes | `test`: `editor/io/store_tests.rs::same_size_content_change_commits_and_verifies`, `::a_late_committed_store_reconciles_the_source_once` |
| `FS-10` | After `Unconfirmed`, the file is not written again until it has been verified | `test`: `editor/io/store_tests.rs::unconfirmed_save_verifies_before_any_rewrite`, `::a_forced_rewrite_cannot_bypass_an_unverified_outcome` |
| `FS-11` | A cancel before the rename leaves no effect | `test`: `adversarial.rs::cancellation_before_publication_leaves_no_effect` |
| `FS-12` | The engine has no file access of its own | `gate`: tauten A001 reports nothing for `strop-engine`, planned #500 |

## Errors

`FsFailure { kind, detail }` (`strop-workspace/src/operation.rs:95-111`), unchanged:

| Kind | From `read` | From `store` |
|---|---|---|
| `Unsupported` | another filesystem; a folder; outside the scope; over the limit; not UTF-8 | a folder, a hard link or a link at the destination |
| `InvalidPath` | a relative path | no file name |
| `Permission` | the file can't be opened | the folder or file can't be written |
| `Conflict` | a link that does not resolve | the baseline no longer matches |
| `Busy` | the file changed while it was read | |
| `Io` | any other failure of the system call | the same |
| `Cancelled` | the ticket was cancelled | cancelled before the rename |

**today:** `LocalFs::read_rope` reports every failure, text that is not UTF-8 included, as `Io` (`namespace/local.rs:31-33,128-134`).

## Migration

| Today | Where | Becomes | Issue |
|---|---|---|---|
| The opener observes by path, then reads by path: two walks, so a file replaced between them gets the other's stamp | `io/open.rs:119-123,185`; `namespace/local.rs:65-91,104-137` | `Fs::read`, one descriptor | #494 |
| The preview opens the file itself with its own limit | `picker/preview.rs:563-610` | `Fs::read` with a 512 KiB limit | #494 |
| Replace planning checks the scope on the path as written, then reads through the startup opener, which follows links: a link under the root that points outside passes | `changes/review/prepare.rs:347-355,421` | `Fs::read` with `Scope::Within`, checked on the resolved path | #494 |
| The watcher's reload reads with `read_rope` from an ungated spawn | `notify/subscribe.rs:116`, `notify/reconcile.rs:384` | `Job::Fs(Read)` | #494, #499 |
| The identity path is computed with `std::fs::canonicalize` beside the read and the write | `io/open.rs:170,199`; `io/save.rs:413,497` | `Read.canonical`; the receipt's `after` | #494 |
| The save's baseline is a modification time | `io/save.rs:429-431`; `Buffer::from_read(.., disk_stamp, ..)` (`strop-core/src/buffer.rs:211`) | `Baseline::Observed`; the buffer keeps the observation | #494 |
| A save runs under `worker::spawn`, where a cancel replaces the outcome | `io/save.rs:204` | a `Write` job: the receipt is always delivered | #499 |
| `LocalFs` and its `ExecutionContext` live in the engine | `editor/namespace/local.rs` | the I/O crate behind `Fs` | #532, #500 |

## Out of scope

What the limit for a document is. Encodings other than UTF-8. Remote filesystems: `ssh://` runs strop on the host (#421, #423), where every file is local. The folder view's operations beyond naming their port. Git, search and language-server reads, which get their own specs when those services are split (#532).
