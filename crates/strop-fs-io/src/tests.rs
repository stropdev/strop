use super::*;
use std::path::Path;
use strop_workspace::operation::*;
use strop_workspace::ResourceLocation;

pub(super) fn with_token<T>(
    work: impl FnOnce(&ExecutionContext, strop_core::worker::CancelToken) -> T,
) -> T {
    let (send, receive) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let owner = strop_core_io::worker::spawn(
        "fs-test-token",
        |_| {},
        move |token| {
            send.send(token).unwrap();
            let _ = wait.recv();
            strop_core::worker::Outcome::Success(())
        },
    );
    let context = ExecutionContext::native();
    let result = work(&context, receive.recv().unwrap());
    drop(release);
    drop(owner);
    result
}
pub(super) fn environment(root: &Path) -> Environment {
    Environment {
        home: Some(root.join("home")),
        data_home: Some(root.join("data")),
    }
}
pub(super) fn intent(
    kind: OperationKind,
    source: Option<&Path>,
    destination: Option<&Path>,
) -> OperationIntent {
    OperationIntent {
        kind,
        source: source.map(|path| ResourceLocation::local(path.to_path_buf())),
        destination: destination.map(|path| ResourceLocation::local(path.to_path_buf())),
        copy_version: CopyVersion::Stored,
        expected_content: None,
        store: None,
    }
}
fn prepare(
    context: &ExecutionContext,
    root: &Path,
    intent: &OperationIntent,
    token: &strop_core::worker::CancelToken,
) -> PreparedOperation {
    local::prepare(intent, false, &environment(root), context, token).unwrap()
}

#[test]
fn move_verification_requires_an_owned_after_version_not_just_inode_occupancy() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let target = root.path().join("target");
    std::fs::write(&source, "owned\n").unwrap();
    with_token(|context, token| {
        let operation = prepare(
            context,
            root.path(),
            &intent(OperationKind::Rename, Some(&source), Some(&target)),
            &token,
        );
        let outcome = local::execute(&operation, None, &[], context, &token);
        let StepOutcome::Committed {
            destination_after,
            publication,
            ..
        } = outcome
        else {
            panic!("rename failed");
        };
        let mut receipt = StepReceipt {
            step: 0,
            operation,
            outcome: StepOutcome::Unconfirmed {
                detail: "lost acknowledgment".into(),
                observed_destination: destination_after,
                recovery: None,
                publication: None,
            },
        };
        assert!(matches!(
            local::verify(&receipt, context, &token).unwrap(),
            VerifiedOutcome::Unknown { .. }
        ));
        if let StepOutcome::Unconfirmed {
            publication: owned, ..
        } = &mut receipt.outcome
        {
            *owned = publication;
        }
        assert!(matches!(
            local::verify(&receipt, context, &token).unwrap(),
            VerifiedOutcome::Committed(_)
        ));
    });
}

#[test]
fn a_directory_emptied_through_checked_operations_can_be_removed() {
    let root = tempfile::tempdir().unwrap();
    with_token(|context, token| {
        let directory = root.path().join("directory");
        std::fs::create_dir(&directory).unwrap();
        let child = directory.join("child");
        for request in [
            intent(OperationKind::CreateFile, None, Some(&child)),
            intent(OperationKind::Remove, Some(&child), None),
            intent(OperationKind::Remove, Some(&directory), None),
        ] {
            let operation = prepare(context, root.path(), &request, &token);
            let outcome = local::execute(&operation, None, &[], context, &token);
            assert!(outcome.is_committed(), "{outcome:?}");
        }
        assert!(!directory.exists());
    });
}

#[test]
fn missing_parents_are_visible_steps_and_only_created_on_apply() {
    let root = tempfile::tempdir().unwrap();
    with_token(|context, token| {
        let target = root.path().join("one/two/new");
        let plan = batch::prepare(
            context,
            &[intent(OperationKind::CreateFile, None, Some(&target))],
            &environment(root.path()),
            &token,
        )
        .unwrap();
        assert!(plan.refused.is_empty(), "{:?}", plan.refused);
        assert_eq!(
            plan.steps
                .iter()
                .map(|step| step.intent.kind)
                .collect::<Vec<_>>(),
            [
                OperationKind::CreateDirectory,
                OperationKind::CreateDirectory,
                OperationKind::CreateFile
            ]
        );
        assert!(!root.path().join("one").exists());
        let receipts = batch::execute(context, &plan, &Default::default(), &token);
        assert!(
            receipts
                .iter()
                .all(|receipt| receipt.outcome.is_committed()),
            "{receipts:?}"
        );
        assert_eq!(std::fs::read(target).unwrap(), b"");
    });
}

#[test]
fn rename_graph_orders_vacancies_and_refuses_cycles_before_mutation() {
    let root = tempfile::tempdir().unwrap();
    with_token(|context, token| {
        let a = root.path().join("a");
        let b = root.path().join("b");
        let c = root.path().join("c");
        std::fs::write(&a, "A").unwrap();
        std::fs::write(&b, "B").unwrap();
        let cycle = batch::prepare(
            context,
            &[
                intent(OperationKind::Rename, Some(&a), Some(&b)),
                intent(OperationKind::Rename, Some(&b), Some(&a)),
            ],
            &environment(root.path()),
            &token,
        )
        .unwrap();
        assert!(cycle.steps.is_empty());
        assert_eq!(cycle.refused.len(), 2);
        assert_eq!(std::fs::read(&a).unwrap(), b"A");
        assert_eq!(std::fs::read(&b).unwrap(), b"B");
        let chain = batch::prepare(
            context,
            &[
                intent(OperationKind::Rename, Some(&a), Some(&b)),
                intent(OperationKind::Rename, Some(&b), Some(&c)),
            ],
            &environment(root.path()),
            &token,
        )
        .unwrap();
        assert!(chain.refused.is_empty(), "{:?}", chain.refused);
        let receipts = batch::execute(context, &chain, &Default::default(), &token);
        assert!(
            receipts
                .iter()
                .all(|receipt| receipt.outcome.is_committed()),
            "{receipts:?}"
        );
        assert!(!a.exists());
        assert_eq!(std::fs::read(&b).unwrap(), b"A");
        assert_eq!(std::fs::read(&c).unwrap(), b"B");
    });
}

#[test]
fn exclusive_creation_and_destination_races_preserve_other_files() {
    let root = tempfile::tempdir().unwrap();
    with_token(|context, token| {
        let file = root.path().join("new.txt");
        let plan = prepare(
            context,
            root.path(),
            &intent(OperationKind::CreateFile, None, Some(&file)),
            &token,
        );
        std::fs::write(&file, "other actor\n").unwrap();
        assert!(matches!(
            local::execute(&plan, None, &[], context, &token),
            StepOutcome::Refused(_)
        ));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "other actor\n");
        let another = root.path().join("empty.txt");
        let plan = prepare(
            context,
            root.path(),
            &intent(OperationKind::CreateFile, None, Some(&another)),
            &token,
        );
        assert!(local::execute(&plan, None, &[], context, &token).is_committed());
        assert_eq!(std::fs::read(another).unwrap(), b"");
    });
}

#[test]
fn rename_directory_and_conflicts_use_no_replace_semantics() {
    let root = tempfile::tempdir().unwrap();
    with_token(|context, token| {
        let source = root.path().join("a");
        let target = root.path().join("b");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("child"), "kept\n").unwrap();
        let plan = prepare(
            context,
            root.path(),
            &intent(OperationKind::Rename, Some(&source), Some(&target)),
            &token,
        );
        assert!(local::execute(&plan, None, &[], context, &token).is_committed());
        assert!(!source.exists());
        assert_eq!(
            std::fs::read_to_string(target.join("child")).unwrap(),
            "kept\n"
        );
        let occupied = root.path().join("occupied");
        let plan = prepare(
            context,
            root.path(),
            &intent(OperationKind::Rename, Some(&target), Some(&occupied)),
            &token,
        );
        std::fs::create_dir(&occupied).unwrap();
        assert!(matches!(
            local::execute(&plan, None, &[], context, &token),
            StepOutcome::Refused(_)
        ));
        assert_eq!(
            std::fs::read_to_string(target.join("child")).unwrap(),
            "kept\n"
        );
    });
}

#[test]
fn stored_and_buffer_copies_publish_exact_bytes_without_changing_source() {
    let root = tempfile::tempdir().unwrap();
    with_token(|context, token| {
        let source = root.path().join("source");
        let stored = root.path().join("stored");
        let live = root.path().join("live");
        std::fs::write(&source, "disk\n").unwrap();
        let plan = prepare(
            context,
            root.path(),
            &intent(OperationKind::Copy, Some(&source), Some(&stored)),
            &token,
        );
        let outcome = local::execute(&plan, None, &[], context, &token);
        assert!(outcome.is_committed(), "{outcome:?}");
        let mut request = intent(OperationKind::Copy, Some(&source), Some(&live));
        request.copy_version = CopyVersion::Buffer;
        let plan =
            local::prepare(&request, false, &environment(root.path()), context, &token).unwrap();
        let outcome = local::execute(
            &plan,
            Some(&ropey::Rope::from_str("unsaved\n")),
            &[],
            context,
            &token,
        );
        assert!(outcome.is_committed(), "{outcome:?}");
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "disk\n");
        assert_eq!(std::fs::read_to_string(stored).unwrap(), "disk\n");
        assert_eq!(std::fs::read_to_string(live).unwrap(), "unsaved\n");
        assert!(std::fs::read_dir(root.path()).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .as_encoded_bytes()
            .starts_with(b".strop-fs-")));
    });
}

#[test]
fn permanent_remove_refuses_nonempty_directories_and_changed_sources() {
    let root = tempfile::tempdir().unwrap();
    with_token(|context, token| {
        let directory = root.path().join("dir");
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(directory.join("child"), "safe\n").unwrap();
        let plan = prepare(
            context,
            root.path(),
            &intent(OperationKind::Remove, Some(&directory), None),
            &token,
        );
        assert!(matches!(
            local::execute(&plan, None, &[], context, &token),
            StepOutcome::Refused(_)
        ));
        assert_eq!(
            std::fs::read_to_string(directory.join("child")).unwrap(),
            "safe\n"
        );
        let file = root.path().join("file");
        std::fs::write(&file, "before").unwrap();
        let plan = prepare(
            context,
            root.path(),
            &intent(OperationKind::Remove, Some(&file), None),
            &token,
        );
        std::fs::write(&file, "after changed").unwrap();
        assert!(matches!(
            local::execute(&plan, None, &[], context, &token),
            StepOutcome::Refused(_)
        ));
        assert_eq!(std::fs::read_to_string(file).unwrap(), "after changed");
    });
}

#[test]
fn trash_is_recoverable_and_restore_refuses_occupied_names() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("home")).unwrap();
    with_token(|context, token| {
        let source = root.path().join("a name.txt");
        std::fs::write(&source, "recover me\n").unwrap();
        let plan = prepare(
            context,
            root.path(),
            &intent(OperationKind::Trash, Some(&source), None),
            &token,
        );
        let outcome = local::execute(&plan, None, &[], context, &token);
        let StepOutcome::Committed {
            recovery: Some(recovery),
            ..
        } = outcome
        else {
            panic!("{outcome:?}")
        };
        assert!(!source.exists());
        assert_eq!(
            std::fs::read_to_string(&recovery.path).unwrap(),
            "recover me\n"
        );
        let restore = prepare(
            context,
            root.path(),
            &intent(OperationKind::Restore, Some(&recovery.path), Some(&source)),
            &token,
        );
        std::fs::write(&source, "new occupant\n").unwrap();
        assert!(matches!(
            local::execute(&restore, None, &[], context, &token),
            StepOutcome::Refused(_)
        ));
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "new occupant\n");
        std::fs::remove_file(&source).unwrap();
        assert!(local::execute(&restore, None, &[], context, &token).is_committed());
        assert_eq!(std::fs::read_to_string(source).unwrap(), "recover me\n");
    });
}

#[test]
fn completed_operations_leave_no_protocol_file_and_listings_hide_leftovers() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("home")).unwrap();
    let folder = root.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    with_token(|context, token| {
        let created = folder.join("new.txt");
        let renamed = folder.join("renamed.txt");
        for step in [
            intent(OperationKind::CreateFile, None, Some(&created)),
            intent(OperationKind::Rename, Some(&created), Some(&renamed)),
            intent(OperationKind::Trash, Some(&renamed), None),
        ] {
            let plan = prepare(context, root.path(), &step, &token);
            assert!(local::execute(&plan, None, &[], context, &token).is_committed());
        }
        let left: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(left.is_empty(), "{left:?}");

        // A crash leaves a lock file; the listing never shows it.
        std::fs::write(folder.join(".strop-lock-00"), "").unwrap();
        std::fs::write(folder.join("kept.txt"), "").unwrap();
        let listed =
            crate::listing::list(context, &ResourceLocation::local(folder.clone()), &token)
                .unwrap();
        let names: Vec<_> = listed
            .snapshot
            .entries
            .iter()
            .map(|entry| entry.name.display())
            .collect();
        assert_eq!(names, ["kept.txt"]);
    });
}

mod store;

fn directory_with_a_stale_lock(root: &Path, with_child: bool) -> std::path::PathBuf {
    let directory = root.join("dir");
    std::fs::create_dir(&directory).unwrap();
    // A crash left the lock file behind: the lock is closed without being released.
    let parent = crate::guard::Parent::open(&directory).unwrap();
    drop(crate::guard::NameLock::acquire(&parent, std::ffi::OsStr::new("old-child")).unwrap());
    if with_child {
        std::fs::write(directory.join("child"), "safe\n").unwrap();
    }
    directory
}

#[test]
fn removing_a_directory_that_holds_only_stale_locks_reports_how_many_it_retired() {
    let root = tempfile::tempdir().unwrap();
    let directory = directory_with_a_stale_lock(root.path(), false);
    with_token(|context, token| {
        let operation = prepare(
            context,
            root.path(),
            &intent(OperationKind::Remove, Some(&directory), None),
            &token,
        );
        let StepOutcome::Committed { warnings, .. } =
            local::execute(&operation, None, &[], context, &token)
        else {
            panic!("an empty directory with only stale locks is removable");
        };
        assert_eq!(
            warnings,
            ["retired 1 quiescent protocol locks before empty-directory removal"]
        );
        assert!(!directory.exists());
    });
}

#[test]
fn a_rename_onto_an_occupied_name_is_refused_and_moves_nothing() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let target = root.path().join("target");
    std::fs::write(&source, "moving\n").unwrap();
    with_token(|context, token| {
        let operation = prepare(
            context,
            root.path(),
            &intent(OperationKind::Rename, Some(&source), Some(&target)),
            &token,
        );
        // the name is taken after preparation: the no-replace rename refuses
        std::fs::write(&target, "occupant\n").unwrap();
        let outcome = local::execute(&operation, None, &[], context, &token);
        let StepOutcome::Refused(failure) = &outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(failure.kind, FsFailureKind::Conflict, "{failure}");
        assert_eq!(std::fs::read(&source).unwrap(), b"moving\n");
        assert_eq!(std::fs::read(&target).unwrap(), b"occupant\n");
    });
}

#[test]
fn a_directory_removal_without_stale_locks_has_nothing_to_report() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("dir");
    std::fs::create_dir(&directory).unwrap();
    with_token(|context, token| {
        let operation = prepare(
            context,
            root.path(),
            &intent(OperationKind::Remove, Some(&directory), None),
            &token,
        );
        let StepOutcome::Committed { warnings, .. } =
            local::execute(&operation, None, &[], context, &token)
        else {
            panic!("an empty directory is removable");
        };
        assert!(warnings.is_empty(), "{warnings:?}");
    });
}

#[test]
fn an_io_error_maps_to_the_failure_kind_a_caller_acts_on() {
    use std::io::{Error, ErrorKind};
    for (kind, expected) in [
        (ErrorKind::PermissionDenied, FsFailureKind::Permission),
        (ErrorKind::AlreadyExists, FsFailureKind::Conflict),
        (ErrorKind::NotFound, FsFailureKind::Conflict),
        (ErrorKind::InvalidInput, FsFailureKind::InvalidPath),
        (ErrorKind::DirectoryNotEmpty, FsFailureKind::Unsupported),
        (ErrorKind::Other, FsFailureKind::Io),
    ] {
        assert_eq!(
            crate::io_failure(Error::from(kind)).kind,
            expected,
            "{kind:?}"
        );
    }
}
