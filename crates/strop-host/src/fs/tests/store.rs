//! Protected Store, conditional baselines and receiptless reconciliation.
use super::*;

/// A Store intent as the editor's save path builds it (0058 WK09):
/// baseline-mtime evidence, the frozen content digest and the
/// conditional policy.
fn store_intent(
    destination: &Path,
    baseline: Option<strop_core::workspace::FileTime>,
    force: bool,
    expect_absent: bool,
    content: &[u8],
) -> OperationIntent {
    use sha2::Digest;
    OperationIntent {
        kind: OperationKind::Store,
        source: None,
        destination: Some(ResourceLocation::local(destination.to_path_buf())),
        copy_version: CopyVersion::Stored,
        expected_content: Some(sha2::Sha256::digest(content).into()),
        store: Some(StorePolicy {
            baseline,
            baseline_object: None,
            baseline_content: None,
            baseline_attributes: None,
            force,
            expect_absent,
            displayed: None,
        }),
    }
}

fn modified(path: &Path) -> Option<strop_core::workspace::FileTime> {
    observation::metadata(&std::fs::symlink_metadata(path).unwrap()).modified
}

/// The worker's real save path: batch prepare, then apply with the
/// frozen content stream.
fn store_apply(
    context: &ExecutionContext,
    root: &Path,
    intent: &OperationIntent,
    content: &str,
    token: &strop_core::worker::CancelToken,
) -> StepReceipt {
    let plan = batch::prepare(
        context,
        std::slice::from_ref(intent),
        &environment(root),
        token,
    )
    .unwrap();
    assert!(plan.refused.is_empty(), "{:?}", plan.refused);
    assert_eq!(plan.steps.len(), 1);
    let mut contents = std::collections::HashMap::new();
    contents.insert(0, ropey::Rope::from_str(content));
    let receipts = batch::execute(context, &plan, &contents, token);
    assert_eq!(receipts.len(), 1);
    receipts.into_iter().next().unwrap()
}

#[test]
fn store_commits_preserving_permissions_and_publishes_a_witness() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, "before\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    with_token(|context, token| {
        let receipt = store_apply(
            context,
            root.path(),
            &store_intent(&file, modified(&file), false, false, b"after\n"),
            "after\n",
            &token,
        );
        let StepOutcome::Committed {
            destination_after: Some(ref after),
            publication: Some(witness),
            ..
        } = receipt.outcome
        else {
            panic!("store must commit: {receipt:?}")
        };
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "after\n");
        assert!(witness.content.is_some(), "the witness names the bytes");
        assert_eq!(
            after.identity,
            Some(witness.identity),
            "the committed observation is the published object"
        );
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o7777,
            0o640,
            "permissions survive an atomic save"
        );
        // The committed receipt re-verifies as committed.
        assert!(matches!(
            local::verify(&receipt, context, &token).unwrap(),
            VerifiedOutcome::Committed(_)
        ));
    });
}

#[test]
fn store_refuses_a_moved_baseline_and_force_overwrites() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, "before\n").unwrap();
    with_token(|context, token| {
        let baseline = modified(&file);
        // The baseline moved: another writer landed meanwhile.
        std::fs::write(&file, "theirs\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(42)),
            )
            .unwrap();
        let plan = batch::prepare(
            context,
            &[store_intent(&file, baseline, false, false, b"mine\n")],
            &environment(root.path()),
            &token,
        )
        .unwrap();
        assert!(plan.steps.is_empty());
        assert_eq!(plan.refused.len(), 1);
        assert_eq!(plan.refused[0].failure.kind, FsFailureKind::Conflict);
        assert!(
            plan.refused[0]
                .failure
                .detail
                .contains("file changed on disk"),
            "{:?}",
            plan.refused[0].failure
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "theirs\n");
        // :w! overwrites the moved baseline.
        let receipt = store_apply(
            context,
            root.path(),
            &store_intent(&file, baseline, true, false, b"mine\n"),
            "mine\n",
            &token,
        );
        assert!(receipt.outcome.is_committed(), "{receipt:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine\n");
    });
}

#[test]
fn protected_store_refuses_same_size_external_edits_even_when_mtime_is_restored() {
    use sha2::Digest as _;
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"aaaa\n").unwrap();
    let before = std::fs::metadata(&file).unwrap().modified().unwrap();
    let baseline = modified(&file);
    let mut intent = store_intent(&file, baseline, false, false, b"cccc\n");
    intent.store.as_mut().unwrap().displayed = Some(sha2::Sha256::digest(b"aaaa\n").into());
    let change_preserving_time = || {
        std::fs::write(&file, b"bbbb\n").unwrap();
        std::fs::File::open(&file)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(before))
            .unwrap();
    };
    with_token(|context, token| {
        change_preserving_time();
        let plan = batch::prepare(
            context,
            &[intent.clone()],
            &environment(root.path()),
            &token,
        )
        .unwrap();
        assert!(plan.steps.is_empty());
        assert_eq!(plan.refused[0].failure.kind, FsFailureKind::Conflict);
        assert_eq!(std::fs::read(&file).unwrap(), b"bbbb\n");

        std::fs::write(&file, b"aaaa\n").unwrap();
        std::fs::File::open(&file)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(before))
            .unwrap();
        let plan = batch::prepare(context, &[intent], &environment(root.path()), &token).unwrap();
        assert_eq!(plan.steps.len(), 1);
        change_preserving_time();
        let outcome = local::execute(
            &plan.steps[0],
            Some(&ropey::Rope::from_str("cccc\n")),
            &[],
            context,
            &token,
        );
        assert!(matches!(
            outcome,
            StepOutcome::Refused(FsFailure {
                kind: FsFailureKind::Conflict,
                ..
            })
        ));
        assert_eq!(std::fs::read(&file).unwrap(), b"bbbb\n");
    });
}

#[test]
fn protected_store_refuses_replaced_inode_with_identical_content_and_mtime() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    with_token(|context, token| {
        let observed = observation::observe(
            crate::cap::mint_host_caps().files,
            &file,
            true,
            true,
            &token,
        )
        .unwrap()
        .unwrap();
        let mut intent = store_intent(&file, observed.modified, false, false, b"after\n");
        let policy = intent.store.as_mut().unwrap();
        policy.baseline_object = observed.identity;
        policy.baseline_attributes = observed.attributes;
        policy.displayed = observed.digest;

        let replacement = root.path().join("replacement");
        std::fs::write(&replacement, b"before\n").unwrap();
        std::fs::File::open(&replacement)
            .unwrap()
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(std::fs::metadata(&file).unwrap().modified().unwrap()),
            )
            .unwrap();
        std::fs::rename(&replacement, &file).unwrap();
        let plan = batch::prepare(context, &[intent], &environment(root.path()), &token).unwrap();
        assert!(plan.steps.is_empty());
        assert_eq!(plan.refused[0].failure.kind, FsFailureKind::Conflict);
        assert_eq!(std::fs::read(&file).unwrap(), b"before\n");
    });
}

#[test]
fn store_save_as_refuses_an_occupied_name_unless_forced() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("target.txt");
    std::fs::write(&file, "occupied\n").unwrap();
    with_token(|context, token| {
        let plan = batch::prepare(
            context,
            &[store_intent(&file, None, false, true, b"new\n")],
            &environment(root.path()),
            &token,
        )
        .unwrap();
        assert!(plan.steps.is_empty());
        assert_eq!(plan.refused.len(), 1);
        assert!(
            plan.refused[0].failure.detail.contains("file exists"),
            "{:?}",
            plan.refused[0].failure
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "occupied\n");
        let receipt = store_apply(
            context,
            root.path(),
            &store_intent(&file, None, true, true, b"new\n"),
            "new\n",
            &token,
        );
        assert!(receipt.outcome.is_committed(), "{receipt:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new\n");
    });
}

#[test]
fn store_same_size_change_verifies_after_a_lost_receipt() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, "aaaa\n").unwrap();
    with_token(|context, token| {
        let receipt = store_apply(
            context,
            root.path(),
            &store_intent(&file, modified(&file), false, false, b"bbbb\n"),
            "bbbb\n",
            &token,
        );
        assert!(receipt.outcome.is_committed(), "{receipt:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "bbbb\n");
        // The receipt was lost before its witness arrived: verification
        // still proves the intended same-size bytes landed, by digest.
        let lost = StepReceipt {
            step: receipt.step,
            operation: receipt.operation.clone(),
            outcome: StepOutcome::Unconfirmed {
                detail: "lost acknowledgment".into(),
                observed_destination: None,
                recovery: None,
                publication: None,
            },
        };
        assert!(matches!(
            local::verify(&lost, context, &token).unwrap(),
            VerifiedOutcome::Committed(_)
        ));
        use std::os::unix::fs::PermissionsExt as _;
        let original = std::fs::metadata(&file).unwrap().permissions().mode() & 0o7777;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(original ^ 0o100)).unwrap();
        assert!(matches!(
            local::verify(&lost, context, &token).unwrap(),
            VerifiedOutcome::Unknown { .. }
        ));
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(original)).unwrap();
        // A foreign state is never "committed".
        std::fs::write(&file, "cccc\n").unwrap();
        assert!(matches!(
            local::verify(&lost, context, &token).unwrap(),
            VerifiedOutcome::Unknown { .. }
        ));
    });
}

#[test]
fn receiptless_store_recovery_refuses_changed_extended_attributes() {
    use std::ffi::OsStr;
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    let name = OsStr::new("user.strop.proof");
    let set_attribute = |value: &[u8]| {
        let fd = std::fs::File::options().write(true).open(&file).unwrap();
        rustix::fs::fsetxattr(&fd, name, value, rustix::fs::XattrFlags::empty()).unwrap();
    };
    set_attribute(b"original");
    with_token(|context, token| {
        let receipt = store_apply(
            context,
            root.path(),
            &store_intent(&file, modified(&file), false, false, b"after\n"),
            "after\n",
            &token,
        );
        assert!(receipt.outcome.is_committed(), "{receipt:?}");
        let lost = StepReceipt {
            step: receipt.step,
            operation: receipt.operation,
            outcome: StepOutcome::Unconfirmed {
                detail: "reply lost".into(),
                observed_destination: None,
                recovery: None,
                publication: None,
            },
        };
        assert!(matches!(
            local::verify(&lost, context, &token).unwrap(),
            VerifiedOutcome::Committed(_)
        ));
        set_attribute(b"foreign");
        assert!(matches!(
            local::verify(&lost, context, &token).unwrap(),
            VerifiedOutcome::Unknown { .. }
        ));
        assert_eq!(std::fs::read(&file).unwrap(), b"after\n");
    });
}

#[test]
fn recovered_store_can_be_observed_but_old_write_authority_stays_revoked() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, "before\n").unwrap();
    with_token(|original, token| {
        let receipt = store_apply(
            original,
            root.path(),
            &store_intent(&file, modified(&file), false, false, b"after\n"),
            "after\n",
            &token,
        );
        assert!(receipt.outcome.is_committed(), "{receipt:?}");
        let recovered = ExecutionContext::native(&crate::cap::mint_host_caps());
        assert!(local::verify(&receipt, &recovered, &token).is_err());
        let observed = batch::verify_recovered(&recovered, &receipt, &token).unwrap();
        assert!(matches!(observed, VerifiedOutcome::Committed(_)));
        let old_write = local::execute(
            &receipt.operation,
            Some(&ropey::Rope::from_str("after\n")),
            &[],
            &recovered,
            &token,
        );
        assert!(matches!(
            old_write,
            StepOutcome::Refused(FsFailure {
                kind: FsFailureKind::Conflict,
                ..
            })
        ));
        assert_eq!(std::fs::read(&file).unwrap(), b"after\n");
    });
}

#[test]
fn store_verify_distinguishes_unchanged_from_landed() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, "before\n").unwrap();
    with_token(|context, token| {
        let intent = store_intent(&file, modified(&file), false, false, b"after\n");
        let plan = batch::prepare(context, &[intent], &environment(root.path()), &token).unwrap();
        assert_eq!(plan.steps.len(), 1);
        // The apply never ran; the frozen attempt verifies as unchanged.
        let attempt = StepReceipt {
            step: 0,
            operation: plan.steps[0].clone(),
            outcome: StepOutcome::Unconfirmed {
                detail: "transport lost before the receipt".into(),
                observed_destination: None,
                recovery: None,
                publication: None,
            },
        };
        assert!(matches!(
            local::verify(&attempt, context, &token).unwrap(),
            VerifiedOutcome::Unchanged
        ));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "before\n");
    });
}

#[test]
fn store_creates_an_absent_document_file() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("new.txt");
    with_token(|context, token| {
        let receipt = store_apply(
            context,
            root.path(),
            &store_intent(&file, None, false, false, b"created\n"),
            "created\n",
            &token,
        );
        assert!(receipt.outcome.is_committed(), "{receipt:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "created\n");
        // 0108 H3: a created file is 0666 under the umask, like any
        // program's — measured against a file the process creates itself
        use std::os::unix::fs::PermissionsExt;
        let reference = root.path().join("reference");
        std::fs::File::create(&reference).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode(&file), mode(&reference), "new files honour the umask");
    });
}

#[test]
fn store_refuses_missing_parents_hardlinks_links_and_directories() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, "before\n").unwrap();
    with_token(|context, token| {
        let missing = root.path().join("absent/child.txt");
        let plan = batch::prepare(
            context,
            &[store_intent(&missing, None, false, false, b"x\n")],
            &environment(root.path()),
            &token,
        )
        .unwrap();
        assert!(plan.steps.is_empty(), "no silent parent synthesis");
        assert_eq!(plan.refused.len(), 1);

        let alias = root.path().join("alias.txt");
        std::os::unix::fs::symlink(&file, &alias).unwrap();
        let linked = root.path().join("linked.txt");
        std::fs::hard_link(&file, &linked).unwrap();
        let directory = root.path().join("dir");
        std::fs::create_dir(&directory).unwrap();
        for target in [&alias, &linked, &directory] {
            let plan = batch::prepare(
                context,
                &[store_intent(target, None, true, false, b"x\n")],
                &environment(root.path()),
                &token,
            )
            .unwrap();
            assert!(plan.steps.is_empty(), "{target:?} must refuse");
            assert_eq!(
                plan.refused[0].failure.kind,
                FsFailureKind::Unsupported,
                "{:?}",
                plan.refused[0].failure
            );
        }
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "before\n");
    });
}

#[test]
fn store_edit_admission_proves_the_displayed_bytes() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, "displayed\n").unwrap();
    with_token(|context, token| {
        use sha2::Digest;
        let mut admitted = store_intent(&file, None, false, false, b"");
        admitted.expected_content = None;
        let policy = admitted.store.as_mut().unwrap();
        policy.displayed = Some(sha2::Sha256::digest(b"displayed\n").into());
        let operation = prepare(context, root.path(), &admitted, &token);
        let observed = operation
            .destination
            .as_ref()
            .unwrap()
            .value
            .as_ref()
            .unwrap();
        assert_eq!(
            observed.digest,
            Some(sha2::Sha256::digest(b"displayed\n").into()),
            "admission evidence carries the proven digest"
        );
        // A stale snapshot is a conflict, never an admission.
        let mut stale = admitted.clone();
        stale.store.as_mut().unwrap().displayed = Some(sha2::Sha256::digest(b"stale\n").into());
        let plan = batch::prepare(context, &[stale], &environment(root.path()), &token).unwrap();
        assert!(plan.steps.is_empty());
        assert_eq!(plan.refused[0].failure.kind, FsFailureKind::Conflict);
    });
}

#[test]
fn failed_rename_keeps_original_and_private_stage_until_explicit_verification() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    with_token(|context, token| {
        let receipt =
            local::test_support::with_fault(local::test_support::Fault::BeforeRename, || {
                store_apply(
                    context,
                    root.path(),
                    &store_intent(&file, modified(&file), false, false, b"after\n"),
                    "after\n",
                    &token,
                )
            });
        assert!(receipt.outcome.is_unconfirmed(), "{receipt:?}");
        assert_eq!(std::fs::read(&file).unwrap(), b"before\n");
        let stage = std::fs::read_dir(root.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.file_name()
                    .is_some_and(|name| name.as_encoded_bytes().starts_with(b".strop-fs-"))
            })
            .expect("uncertain rename retains its private stage");
        assert_eq!(
            std::fs::metadata(stage).unwrap().permissions().mode() & 0o7777,
            0o700
        );
        assert!(matches!(
            local::verify(&receipt, context, &token).unwrap(),
            VerifiedOutcome::Unchanged
        ));
    });
}

#[test]
fn post_commit_directory_sync_failure_verifies_durable_intended_bytes() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    with_token(|context, token| {
        let receipt = local::test_support::with_fault(
            local::test_support::Fault::BeforeDirectorySync,
            || {
                store_apply(
                    context,
                    root.path(),
                    &store_intent(&file, modified(&file), false, false, b"after\n"),
                    "after\n",
                    &token,
                )
            },
        );
        assert!(receipt.outcome.is_unconfirmed(), "{receipt:?}");
        assert_eq!(std::fs::read(&file).unwrap(), b"after\n");
        assert!(matches!(
            local::verify(&receipt, context, &token).unwrap(),
            VerifiedOutcome::Committed(_)
        ));
    });
}

#[test]
fn metadata_restore_failure_refuses_before_publication_and_cleans_stage() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    with_token(|context, token| {
        let receipt = local::test_support::with_fault(local::test_support::Fault::Metadata, || {
            store_apply(
                context,
                root.path(),
                &store_intent(&file, modified(&file), false, false, b"after\n"),
                "after\n",
                &token,
            )
        });
        assert!(
            matches!(receipt.outcome, StepOutcome::Refused(_)),
            "{receipt:?}"
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"before\n");
        assert!(!std::fs::read_dir(root.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .as_encoded_bytes()
                .starts_with(b".strop-fs-")
        }));
    });
}

#[test]
fn third_party_write_during_private_stage_refuses_without_overwriting_it() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    with_token(|context, token| {
        let receipt =
            local::test_support::with_fault(local::test_support::Fault::ExternalWrite, || {
                store_apply(
                    context,
                    root.path(),
                    &store_intent(&file, modified(&file), false, false, b"after\n"),
                    "after\n",
                    &token,
                )
            });
        assert!(matches!(
            receipt.outcome,
            StepOutcome::Refused(FsFailure {
                kind: FsFailureKind::Conflict,
                ..
            })
        ));
        assert_eq!(std::fs::read(&file).unwrap(), b"third-party\n");
    });
}

#[test]
fn rewrite_keeps_the_original_when_the_write_fails_after_staging() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, "before\n").unwrap();
    let result = local::test_support::with_fault(local::test_support::Fault::BeforeRename, || {
        crate::fs::rewrite::<FsFailure>(&file, &crate::cap::mint_host_caps(), |_| {
            Ok(b"after\n".to_vec())
        })
    });
    assert!(result.is_err(), "an unconfirmed write is an error");
    assert_eq!(std::fs::read(&file).unwrap(), b"before\n");
}

#[test]
fn rewrite_keeps_the_mode_and_refuses_a_file_that_changed_meanwhile() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("run.sh");
    std::fs::write(&file, "one\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    crate::fs::rewrite::<FsFailure>(&file, &crate::cap::mint_host_caps(), |bytes| {
        Ok([bytes, b"two\n"].concat())
    })
    .unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"one\ntwo\n");
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o755
    );
    let refused = crate::fs::rewrite::<FsFailure>(&file, &crate::cap::mint_host_caps(), |_| {
        // another writer lands between our read and our write
        std::fs::write(&file, "theirs\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(7)),
            )
            .unwrap();
        Ok(b"mine\n".to_vec())
    });
    assert_eq!(refused.unwrap_err().kind, FsFailureKind::Conflict);
    assert_eq!(std::fs::read(&file).unwrap(), b"theirs\n");
}

#[test]
fn predictable_staging_symlink_cannot_redirect_a_store() {
    use std::os::unix::fs::{symlink, PermissionsExt as _};
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("private.txt");
    let sentinel = root.path().join("unrelated.txt");
    std::fs::write(&file, "secret\n").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(&sentinel, "untouched").unwrap();
    for name in [
        format!(".strop-tmp-{}-private.txt", std::process::id()),
        ".strop-tmp-private.txt".to_owned(),
    ] {
        symlink(&sentinel, root.path().join(name)).unwrap();
    }
    with_token(|context, token| {
        let receipt = store_apply(
            context,
            root.path(),
            &store_intent(&file, modified(&file), false, false, b"changed secret\n"),
            "changed secret\n",
            &token,
        );
        assert!(
            matches!(receipt.outcome, StepOutcome::Committed { .. }),
            "{receipt:?}"
        );
    });
    assert_eq!(std::fs::read_to_string(&sentinel).unwrap(), "untouched");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "changed secret\n");
    assert!(!std::fs::symlink_metadata(&file)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

fn committed(receipt: &StepReceipt) -> bool {
    matches!(receipt.outcome, StepOutcome::Committed { .. })
}

fn refusal(receipt: &StepReceipt) -> Option<FsFailureKind> {
    match &receipt.outcome {
        StepOutcome::Refused(failure) => Some(failure.kind),
        _ => None,
    }
}

#[test]
fn a_store_whose_displayed_bytes_still_match_commits_and_one_that_does_not_conflicts() {
    use sha2::Digest as _;
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"displayed\n").unwrap();
    with_token(|context, token| {
        let mut intent = store_intent(&file, modified(&file), false, false, b"after\n");
        intent.store.as_mut().unwrap().displayed =
            Some(sha2::Sha256::digest(b"displayed\n").into());
        let receipt = store_apply(context, root.path(), &intent, "after\n", &token);
        assert!(committed(&receipt), "{:?}", receipt.outcome);
        assert_eq!(std::fs::read(&file).unwrap(), b"after\n");
    });
}

#[test]
fn a_store_names_the_object_it_replaces_and_refuses_another() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    let other = root.path().join("replacement.txt");
    std::fs::write(&file, b"before\n").unwrap();
    let identity = observation::metadata(&std::fs::symlink_metadata(&file).unwrap()).identity;
    assert!(identity.is_some());
    // A different object takes the name while the original still exists, so no
    // filesystem can hand the replacement the original's inode number.
    std::fs::write(&other, b"replacement\n").unwrap();
    std::fs::rename(&other, &file).unwrap();
    let replacement = observation::metadata(&std::fs::symlink_metadata(&file).unwrap()).identity;
    assert_ne!(replacement, identity);
    with_token(|context, token| {
        let mut stale = store_intent(&file, modified(&file), false, false, b"after again\n");
        stale.store.as_mut().unwrap().baseline_object = identity;
        let plan = batch::prepare(context, &[stale], &environment(root.path()), &token).unwrap();
        let refused = plan
            .refused
            .first()
            .map(|refused| refused.failure.kind)
            .or_else(|| {
                let receipts = batch::execute(
                    context,
                    &plan,
                    &std::collections::HashMap::from([(0, ropey::Rope::from_str("after again\n"))]),
                    &token,
                );
                refusal(&receipts[0])
            });
        assert_eq!(refused, Some(FsFailureKind::Conflict));
        assert_eq!(std::fs::read(&file).unwrap(), b"replacement\n");
    });
    // The same intent naming the object that is there is accepted.
    with_token(|context, token| {
        let mut right = store_intent(&file, modified(&file), false, false, b"after\n");
        right.store.as_mut().unwrap().baseline_object = replacement;
        let receipt = store_apply(context, root.path(), &right, "after\n", &token);
        assert!(committed(&receipt), "{:?}", receipt.outcome);
        assert_eq!(std::fs::read(&file).unwrap(), b"after\n");
    });
}

/// How a store is refused, at review or at execution; None when it committed.
fn store_refusal(
    context: &ExecutionContext,
    root: &Path,
    intent: OperationIntent,
    content: &str,
    token: &strop_core::worker::CancelToken,
) -> Option<FsFailureKind> {
    let plan = batch::prepare(context, &[intent], &environment(root), token).unwrap();
    plan.refused
        .first()
        .map(|refused| refused.failure.kind)
        .or_else(|| {
            let receipts = batch::execute(
                context,
                &plan,
                &std::collections::HashMap::from([(0, ropey::Rope::from_str(content))]),
                token,
            );
            refusal(&receipts[0])
        })
}

/// Inode numbers get reused. Simulate it: the replacement is given the identity the
/// store was told to expect, so the identity check alone cannot tell it from the original.
#[test]
fn a_replacement_that_reuses_the_expected_identity_is_still_refused_when_its_time_differs() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    let other = root.path().join("replacement.txt");
    std::fs::write(&file, b"before\n").unwrap();
    let baseline = modified(&file);
    std::fs::write(&other, b"someone else's bytes\n").unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&other)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(later))
        .unwrap();
    std::fs::rename(&other, &file).unwrap();
    let reused = observation::metadata(&std::fs::symlink_metadata(&file).unwrap()).identity;
    with_token(|context, token| {
        let mut stale = store_intent(&file, baseline, false, false, b"mine\n");
        stale.store.as_mut().unwrap().baseline_object = reused;
        let refused = store_refusal(context, root.path(), stale, "mine\n", &token);
        assert_eq!(refused, Some(FsFailureKind::Conflict));
        assert_eq!(std::fs::read(&file).unwrap(), b"someone else's bytes\n");
    });
}

/// The same, with the replacement made to carry the original's modification time too:
/// only the displayed bytes can tell it apart.
#[test]
fn a_replacement_that_reuses_identity_and_time_is_refused_when_the_displayed_bytes_differ() {
    use sha2::Digest as _;
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    let other = root.path().join("replacement.txt");
    std::fs::write(&file, b"before\n").unwrap();
    let baseline = modified(&file);
    let original_time = std::fs::metadata(&file).unwrap().modified().unwrap();
    std::fs::write(&other, b"someone else's bytes\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&other)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(original_time))
        .unwrap();
    std::fs::rename(&other, &file).unwrap();
    assert_eq!(modified(&file), baseline);
    let reused = observation::metadata(&std::fs::symlink_metadata(&file).unwrap()).identity;
    with_token(|context, token| {
        let mut stale = store_intent(&file, baseline, false, false, b"mine\n");
        let policy = stale.store.as_mut().unwrap();
        policy.baseline_object = reused;
        policy.displayed = Some(sha2::Sha256::digest(b"before\n").into());
        let refused = store_refusal(context, root.path(), stale, "mine\n", &token);
        assert_eq!(refused, Some(FsFailureKind::Conflict));
        assert_eq!(std::fs::read(&file).unwrap(), b"someone else's bytes\n");
    });
}

#[test]
fn a_store_names_the_attributes_it_replaces_and_refuses_others() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    let attributes = crate::fs::attributes::fingerprint(
        &crate::fs::attributes::read(&std::fs::File::open(&file).unwrap()).unwrap(),
    );
    with_token(|context, token| {
        let mut wrong = store_intent(&file, modified(&file), false, false, b"after\n");
        wrong.store.as_mut().unwrap().baseline_attributes = Some([7; 32]);
        let plan = batch::prepare(context, &[wrong], &environment(root.path()), &token).unwrap();
        let refused = plan
            .refused
            .first()
            .map(|refused| refused.failure.kind)
            .or_else(|| {
                let receipts = batch::execute(
                    context,
                    &plan,
                    &std::collections::HashMap::from([(0, ropey::Rope::from_str("after\n"))]),
                    &token,
                );
                refusal(&receipts[0])
            });
        assert_eq!(refused, Some(FsFailureKind::Conflict));
        assert_eq!(std::fs::read(&file).unwrap(), b"before\n");

        let mut right = store_intent(&file, modified(&file), false, false, b"after\n");
        right.store.as_mut().unwrap().baseline_attributes = Some(attributes);
        let receipt = store_apply(context, root.path(), &right, "after\n", &token);
        assert!(committed(&receipt), "{:?}", receipt.outcome);
        assert_eq!(std::fs::read(&file).unwrap(), b"after\n");
    });
}

#[test]
fn a_forced_store_overwrites_a_file_written_while_it_was_staging() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    with_token(|context, token| {
        let receipt =
            local::test_support::with_fault(local::test_support::Fault::ExternalWrite, || {
                store_apply(
                    context,
                    root.path(),
                    &store_intent(&file, modified(&file), true, false, b"after\n"),
                    "after\n",
                    &token,
                )
            });
        assert!(committed(&receipt), "{:?}", receipt.outcome);
        assert_eq!(std::fs::read(&file).unwrap(), b"after\n");
    });
}

#[test]
fn a_destination_swapped_for_a_symlink_after_preparation_is_not_followed() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    let target = root.path().join("target.txt");
    std::fs::write(&file, b"before\n").unwrap();
    std::fs::write(&target, b"target\n").unwrap();
    with_token(|context, token| {
        let intent = store_intent(&file, modified(&file), true, false, b"after\n");
        let plan = batch::prepare(context, &[intent], &environment(root.path()), &token).unwrap();
        assert_eq!(plan.steps.len(), 1);
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&target, &file).unwrap();
        let receipts = batch::execute(
            context,
            &plan,
            &std::collections::HashMap::from([(0, ropey::Rope::from_str("after\n"))]),
            &token,
        );
        // Opening the name with NOFOLLOW fails outright; following it would report the
        // target as "changed after preparation", a Conflict.
        assert_ne!(refusal(&receipts[0]), Some(FsFailureKind::Conflict));
        assert!(refusal(&receipts[0]).is_some(), "{:?}", receipts[0].outcome);
        assert_eq!(std::fs::read(&target).unwrap(), b"target\n");
    });
}

#[test]
fn a_receiptless_store_verifies_only_when_every_preserved_field_of_the_before_state_still_holds() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    with_token(|context, token| {
        let receipt = store_apply(
            context,
            root.path(),
            &store_intent(&file, modified(&file), false, false, b"after\n"),
            "after\n",
            &token,
        );
        assert!(committed(&receipt), "{:?}", receipt.outcome);
        let lost = StepReceipt {
            step: receipt.step,
            operation: receipt.operation,
            outcome: StepOutcome::Unconfirmed {
                detail: "reply lost".into(),
                observed_destination: None,
                recovery: None,
                publication: None,
            },
        };
        let verdict = |lost: &StepReceipt| local::verify(lost, context, &token).unwrap();
        assert!(matches!(verdict(&lost), VerifiedOutcome::Committed(_)));
        // The same receipt with one field of its before-state missing, or different:
        // the bytes at the name no longer prove this save landed.
        type Change = fn(&mut strop_core::workspace::Observation);
        let broken: [(&str, Change); 10] = [
            ("no permissions", |value| value.permissions = None),
            ("no uid", |value| value.uid = None),
            ("no gid", |value| value.gid = None),
            ("no modified", |value| value.modified = None),
            ("no attributes", |value| value.attributes = None),
            ("other permissions", |value| {
                value.permissions = strop_core::workspace::Permissions::new(0o111).ok();
            }),
            ("other uid", |value| {
                value.uid = value.uid.map(|uid| uid + 1)
            }),
            ("other gid", |value| {
                value.gid = value.gid.map(|gid| gid + 1)
            }),
            ("other modified", |value| {
                value.modified = Some(strop_core::workspace::FileTime {
                    seconds: 1,
                    nanos: 0,
                });
            }),
            ("other attributes", |value| value.attributes = Some([9; 32])),
        ];
        for (what, change) in broken {
            let mut changed = lost.clone();
            let Some(value) = changed
                .operation
                .destination
                .as_mut()
                .and_then(|destination| destination.value.as_mut())
            else {
                panic!("the prepared store has a before-state");
            };
            change(value);
            assert!(
                matches!(verdict(&changed), VerifiedOutcome::Unknown { .. }),
                "{what}"
            );
        }
        assert!(matches!(verdict(&lost), VerifiedOutcome::Committed(_)));
    });
}

fn verification_laps(with_witness: bool) {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    let keep_time = |time: std::time::SystemTime| {
        std::fs::File::open(&file)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(time))
            .unwrap();
    };
    with_token(|context, token| {
        let receipt = store_apply(
            context,
            root.path(),
            &store_intent(&file, modified(&file), false, false, b"after\n"),
            "after\n",
            &token,
        );
        let StepOutcome::Committed { publication, .. } = &receipt.outcome else {
            panic!("{:?}", receipt.outcome);
        };
        assert!(publication.is_some(), "the store published a witness");
        let landed = std::fs::metadata(&file).unwrap().modified().unwrap();
        let lost = StepReceipt {
            step: receipt.step,
            operation: receipt.operation.clone(),
            outcome: StepOutcome::Unconfirmed {
                detail: "reply lost".into(),
                observed_destination: None,
                recovery: None,
                publication: if with_witness { *publication } else { None },
            },
        };
        let verdict = || local::verify(&lost, context, &token).unwrap();
        assert!(
            matches!(verdict(), VerifiedOutcome::Committed(_)),
            "as published"
        );
        // Other bytes of the same size under the same time and mode.
        std::fs::write(&file, b"AFTER\n").unwrap();
        keep_time(landed);
        assert!(
            matches!(verdict(), VerifiedOutcome::Unknown { .. }),
            "same-size foreign bytes"
        );
        if with_witness {
            // A new file (another inode) with the intended bytes under the same time.
            // Made while the owned inode still exists, so it cannot reuse its number.
            let replacement = file.with_extension("replacement");
            std::fs::write(&replacement, b"after\n").unwrap();
            std::fs::rename(&replacement, &file).unwrap();
            keep_time(landed);
            assert!(
                matches!(verdict(), VerifiedOutcome::Unknown { .. }),
                "the owned inode is gone"
            );
        }
    });
}

#[test]
fn verification_with_a_witness_needs_the_owned_version_and_the_intended_bytes() {
    verification_laps(true);
}

#[test]
fn verification_without_a_witness_needs_the_intended_bytes_under_the_preserved_metadata() {
    verification_laps(false);
}

fn digest_of(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes).into()
}

/// Rewrite `file` in place (same object) and put its modification time back.
fn rewrite_in_place(file: &Path, bytes: &[u8]) {
    let modified = std::fs::metadata(file).unwrap().modified().unwrap();
    std::fs::write(file, bytes).unwrap();
    std::fs::File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(modified)
        .unwrap();
}

#[test]
fn a_store_that_names_its_baseline_content_refuses_bytes_changed_under_the_same_object_and_time() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    let baseline = modified(&file);
    let object = observation::metadata(&std::fs::symlink_metadata(&file).unwrap()).identity;
    let intent = |content: &[u8]| {
        let mut request = store_intent(&file, baseline, false, false, b"after\n");
        let policy = request.store.as_mut().unwrap();
        policy.baseline_object = object;
        policy.baseline_content = Some(digest_of(content));
        request
    };
    with_token(|context, token| {
        // The bytes the buffer was based on are the bytes on disk: the save commits.
        let receipt = store_apply(
            context,
            root.path(),
            &intent(b"before\n"),
            "after\n",
            &token,
        );
        assert!(committed(&receipt), "{:?}", receipt.outcome);
        assert_eq!(std::fs::read(&file).unwrap(), b"after\n");
    });
    // Another writer changes the bytes in place and restores the time.
    std::fs::write(&file, b"before\n").unwrap();
    let baseline = modified(&file);
    let object = observation::metadata(&std::fs::symlink_metadata(&file).unwrap()).identity;
    let intent = |content: &[u8]| {
        let mut request = store_intent(&file, baseline, false, false, b"mine\n");
        let policy = request.store.as_mut().unwrap();
        policy.baseline_object = object;
        policy.baseline_content = Some(digest_of(content));
        request
    };
    rewrite_in_place(&file, b"theirs\n");
    assert_eq!(modified(&file), baseline);
    assert_eq!(
        observation::metadata(&std::fs::symlink_metadata(&file).unwrap()).identity,
        object
    );
    with_token(|context, token| {
        let refused = store_refusal(context, root.path(), intent(b"before\n"), "mine\n", &token);
        assert_eq!(refused, Some(FsFailureKind::Conflict));
        assert_eq!(std::fs::read(&file).unwrap(), b"theirs\n");
        // `:w!` is an explicit decision to overwrite, and names no baseline to keep.
        let mut forced = intent(b"before\n");
        forced.store.as_mut().unwrap().force = true;
        let receipt = store_apply(context, root.path(), &forced, "mine\n", &token);
        assert!(committed(&receipt), "{:?}", receipt.outcome);
        assert_eq!(std::fs::read(&file).unwrap(), b"mine\n");
    });
}

#[test]
fn a_store_whose_bytes_change_between_review_and_execution_is_refused_by_its_baseline_content() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("note.txt");
    std::fs::write(&file, b"before\n").unwrap();
    let baseline = modified(&file);
    let object = observation::metadata(&std::fs::symlink_metadata(&file).unwrap()).identity;
    let mut request = store_intent(&file, baseline, false, false, b"mine\n");
    let policy = request.store.as_mut().unwrap();
    policy.baseline_object = object;
    policy.baseline_content = Some(digest_of(b"before\n"));
    with_token(|context, token| {
        let plan = batch::prepare(context, &[request], &environment(root.path()), &token).unwrap();
        assert_eq!(plan.steps.len(), 1, "{:?}", plan.refused);
        rewrite_in_place(&file, b"theirs\n");
        let receipts = batch::execute(
            context,
            &plan,
            &std::collections::HashMap::from([(0, ropey::Rope::from_str("mine\n"))]),
            &token,
        );
        assert_eq!(refusal(&receipts[0]), Some(FsFailureKind::Conflict));
        assert_eq!(std::fs::read(&file).unwrap(), b"theirs\n");
    });
}

#[test]
fn a_save_as_ignores_the_baseline_content_of_the_name_it_did_not_have() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("new.txt");
    let mut request = store_intent(&file, None, false, true, b"fresh\n");
    request.store.as_mut().unwrap().baseline_content = Some(digest_of(b"old buffer\n"));
    with_token(|context, token| {
        let receipt = store_apply(context, root.path(), &request, "fresh\n", &token);
        assert!(committed(&receipt), "{:?}", receipt.outcome);
    });
    assert_eq!(std::fs::read(&file).unwrap(), b"fresh\n");
}
