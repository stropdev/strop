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

#[test]
fn a_prepared_step_is_not_run_by_another_session() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let target = root.path().join("target");
    std::fs::write(&source, "x").unwrap();
    let operation = with_token(|context, token| {
        prepare(
            context,
            root.path(),
            &intent(OperationKind::Rename, Some(&source), Some(&target)),
            &token,
        )
    });
    // A second context is a second incarnation, with the same principal.
    let outcome =
        with_token(|context, token| local::execute(&operation, None, &[], context, &token));
    let StepOutcome::Refused(failure) = &outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(failure.kind, FsFailureKind::Conflict);
    assert!(failure.detail.contains("capability changed"), "{failure}");
    assert!(source.exists() && !target.exists(), "nothing moved");
}

fn hold(path: &Path) -> crate::guard::NameLock {
    let parent = crate::guard::Parent::open(path.parent().unwrap()).unwrap();
    crate::guard::NameLock::acquire(&parent, path.file_name().unwrap()).unwrap()
}

#[test]
fn a_step_takes_the_lock_of_every_name_it_touches() {
    let root = tempfile::tempdir().unwrap();
    for (what, copy_version) in [
        ("stored", CopyVersion::Stored),
        ("buffer", CopyVersion::Buffer),
    ] {
        let source = root.path().join(format!("source-{what}"));
        let target = root.path().join(format!("target-{what}"));
        std::fs::write(&source, "disk\n").unwrap();
        for held_name in [&source, &target] {
            let lock = hold(held_name);
            let mut request = intent(OperationKind::Copy, Some(&source), Some(&target));
            request.copy_version = copy_version;
            let rope = ropey::Rope::from_str("buffer\n");
            let outcome = with_token(|context, token| {
                let operation = prepare(context, root.path(), &request, &token);
                local::execute(
                    &operation,
                    (copy_version == CopyVersion::Buffer).then_some(&rope),
                    &[],
                    context,
                    &token,
                )
            });
            let StepOutcome::Refused(failure) = &outcome else {
                panic!("{what}, {held_name:?} held: {outcome:?}");
            };
            assert_eq!(failure.kind, FsFailureKind::Busy, "{what}: {failure}");
            assert!(!target.exists());
            lock.release().unwrap();
        }
    }
}

#[test]
fn a_step_that_expects_a_vacated_destination_needs_the_committed_step_that_vacated_it() {
    use strop_workspace::operation::StepReceipt;
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("a");
    let b = root.path().join("b");
    let c = root.path().join("c");
    std::fs::write(&a, "a").unwrap();
    std::fs::write(&b, "b").unwrap();
    with_token(|context, token| {
        let plan = batch::prepare(
            context,
            &[
                intent(OperationKind::Rename, Some(&a), Some(&b)),
                intent(OperationKind::Rename, Some(&b), Some(&c)),
            ],
            &environment(root.path()),
            &token,
        )
        .unwrap();
        assert!(plan.refused.is_empty(), "{:?}", plan.refused);
        // b goes first, then a takes its name.
        assert_eq!(plan.steps[0].source.as_ref().unwrap().location.path, b);
        let (vacating, taking) = (&plan.steps[0], &plan.steps[1]);
        assert_eq!(taking.dependencies, [0]);
        std::fs::rename(&b, &c).unwrap();
        let committed_receipt = StepReceipt {
            step: 0,
            operation: vacating.clone(),
            outcome: StepOutcome::Committed {
                source_after: None,
                destination_after: None,
                recovery: None,
                warnings: vec![],
                publication: None,
            },
        };
        let mut not_committed = committed_receipt.clone();
        not_committed.outcome = StepOutcome::Refused(FsFailure::new(FsFailureKind::Conflict, "no"));
        let mut other_step = committed_receipt.clone();
        other_step.step = 7;
        let mut other_source = committed_receipt.clone();
        other_source.operation.source.as_mut().unwrap().location =
            ResourceLocation::local(root.path().join("elsewhere"));
        let mut other_object = committed_receipt.clone();
        if let Some(value) = other_object
            .operation
            .source
            .as_mut()
            .unwrap()
            .value
            .as_mut()
        {
            value.identity = Some(strop_workspace::ObjectId {
                device: 1,
                inode: 2,
            });
        }
        for (what, receipts) in [
            ("no receipt", vec![]),
            ("an uncommitted receipt", vec![not_committed]),
            ("another step's receipt", vec![other_step]),
            ("a receipt for another name", vec![other_source]),
            ("a receipt for another object", vec![other_object]),
        ] {
            let outcome = local::execute(taking, None, &receipts, context, &token);
            let StepOutcome::Refused(failure) = &outcome else {
                panic!("{what}: {outcome:?}");
            };
            assert!(
                failure.detail.contains("vacancy was not established"),
                "{what}: {failure}"
            );
        }
        let outcome = local::execute(taking, None, &[committed_receipt], context, &token);
        assert!(outcome.is_committed(), "{outcome:?}");
        assert_eq!(std::fs::read(&b).unwrap(), b"a");
    });
}

#[test]
fn a_buffer_copy_of_a_name_that_was_never_saved_locks_only_what_exists() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("a")).unwrap();
    std::fs::create_dir(root.path().join("b")).unwrap();
    let never_saved = root.path().join("a").join("scratch");
    let live = root.path().join("b").join("live");
    let mut request = intent(OperationKind::Copy, Some(&never_saved), Some(&live));
    request.copy_version = CopyVersion::Buffer;
    with_token(|context, token| {
        let operation = prepare(context, root.path(), &request, &token);
        let outcome = local::execute(
            &operation,
            Some(&ropey::Rope::from_str("unsaved\n")),
            &[],
            context,
            &token,
        );
        assert!(outcome.is_committed(), "{outcome:?}");
    });
    assert_eq!(std::fs::read(&live).unwrap(), b"unsaved\n");
    assert!(!never_saved.exists());
}

#[test]
fn copying_out_of_the_native_trash_coordinates_in_the_trash_root_not_in_the_files_directory() {
    let root = tempfile::tempdir().unwrap();
    let original = root.path().join("original.txt");
    std::fs::write(&original, "kept\n").unwrap();
    let copy_out = root.path().join("copy-out.txt");
    with_token(|context, token| {
        let trash = prepare(
            context,
            root.path(),
            &intent(OperationKind::Trash, Some(&original), None),
            &token,
        );
        let StepOutcome::Committed {
            recovery: Some(recovery),
            ..
        } = local::execute(&trash, None, &[], context, &token)
        else {
            panic!("the file was trashed");
        };
        let files = recovery.path.parent().unwrap().to_path_buf();
        let trash_root = files.parent().unwrap().to_path_buf();
        let copy = prepare(
            context,
            root.path(),
            &intent(OperationKind::Copy, Some(&recovery.path), Some(&copy_out)),
            &token,
        );
        // A managed source is serialised in the Trash root under its whole path: another
        // participant holding that name there keeps the copy out.
        let parent = crate::guard::Parent::open(&trash_root).unwrap();
        let held = crate::guard::NameLock::acquire(&parent, recovery.path.as_os_str()).unwrap();
        let outcome = local::execute(&copy, None, &[], context, &token);
        let StepOutcome::Refused(failure) = &outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(failure.kind, FsFailureKind::Busy, "{failure}");
        assert!(!copy_out.exists());
        held.release().unwrap();
        // A lock on the plain name in the files directory is not that coordination.
        let plain = hold(&recovery.path);
        let outcome = local::execute(&copy, None, &[], context, &token);
        assert!(outcome.is_committed(), "{outcome:?}");
        plain.release().unwrap();
        assert_eq!(std::fs::read(&copy_out).unwrap(), b"kept\n");
    });
}

#[test]
fn a_move_across_filesystems_is_a_proven_refusal_that_leaves_the_source_alone() {
    use std::os::unix::fs::MetadataExt;
    let here = tempfile::tempdir().unwrap();
    let Ok(there) = tempfile::tempdir_in("/dev/shm") else {
        return;
    };
    if std::fs::metadata(here.path()).unwrap().dev()
        == std::fs::metadata(there.path()).unwrap().dev()
    {
        return;
    }
    let source = here.path().join("source");
    let target = there.path().join("target");
    std::fs::write(&source, "x").unwrap();
    let outcome = with_token(|context, token| {
        let operation = local::prepare(
            &intent(OperationKind::Rename, Some(&source), Some(&target)),
            false,
            &environment(here.path()),
            context,
            &token,
        );
        let operation = match operation {
            Ok(operation) => operation,
            Err(error) => {
                // Refusing at review is as good: the move never starts.
                assert!(!target.exists(), "{error}");
                return None;
            }
        };
        Some(local::execute(&operation, None, &[], context, &token))
    });
    assert!(source.exists() && !target.exists());
    if let Some(outcome) = outcome {
        let StepOutcome::Refused(failure) = &outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(failure.kind, FsFailureKind::Unsupported);
        assert!(failure.detail.contains("cross-filesystem"), "{failure}");
    }
}
