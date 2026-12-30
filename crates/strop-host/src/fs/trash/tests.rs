use super::*;
use crate::fs::tests::{environment, intent, with_token};

#[test]
fn committed_rename_with_io_error_retains_trash_metadata_and_verifiable_recovery() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("original.txt");
    std::fs::write(&source, "original bytes").unwrap();
    with_token(|context, token| {
        let operation = crate::fs::local::prepare(
            &intent(OperationKind::Trash, Some(&source), None),
            false,
            &environment(root.path()),
            context,
            &token,
        )
        .unwrap();
        let result = execute_with(
            crate::cap::mint_host_caps().files,
            &operation,
            crate::cap::mint_host_caps().wall_clock,
            &token,
            |from, name, to, destination| {
                rustix::fs::renameat_with(
                    from,
                    name,
                    to,
                    destination,
                    rustix::fs::RenameFlags::NOREPLACE,
                )
                .map_err(crate::fs::local::rename_error)?;
                Err(failure(
                    FsFailureKind::Io,
                    "injected lost rename acknowledgment",
                ))
            },
        );
        assert!(!source.exists(), "the native move actually happened");
        let outcome = result.unwrap();
        let StepOutcome::Unconfirmed {
            recovery: Some(recovery),
            publication: Some(_),
            ..
        } = &outcome
        else {
            panic!("ambiguous publication lost its owned recovery evidence: {outcome:?}");
        };
        assert_eq!(std::fs::read(&recovery.path).unwrap(), b"original bytes");
        let info_name = format!(
            "{}.trashinfo",
            recovery.path.file_name().unwrap().to_str().unwrap()
        );
        let info = recovery
            .path
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("info")
            .join(info_name);
        let metadata = std::fs::read_to_string(info).unwrap();
        assert!(metadata.contains(&format!(
            "Path={}\n",
            strop_core::workspace::addr::uri::encode_path(&source)
        )));
        let receipt = strop_core::workspace::operation::StepReceipt {
            step: 0,
            operation,
            outcome,
        };
        assert!(matches!(
            crate::fs::local::verify(&receipt, context, &token).unwrap(),
            strop_core::workspace::operation::VerifiedOutcome::Committed(_)
        ));
    });
}

#[test]
fn the_deletion_date_is_a_local_iso_timestamp_that_is_now() {
    let date = deletion_date(crate::cap::mint_host_caps().wall_clock).unwrap();
    let bytes = date.as_bytes();
    assert_eq!(bytes.len(), 19, "{date}");
    for (index, byte) in bytes.iter().enumerate() {
        match index {
            4 | 7 => assert_eq!(*byte, b'-', "{date}"),
            10 => assert_eq!(*byte, b'T', "{date}"),
            13 | 16 => assert_eq!(*byte, b':', "{date}"),
            _ => assert!(byte.is_ascii_digit(), "{date}"),
        }
    }
    let year: i32 = date[..4].parse().unwrap();
    assert!(year >= 2024, "{date}");
}

#[test]
fn a_shared_trash_must_be_a_sticky_directory() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("shared");
    std::fs::create_dir(&directory).unwrap();
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(
        !valid_shared(crate::cap::mint_host_caps().files, &directory).unwrap(),
        "not sticky"
    );
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o1777)).unwrap();
    assert!(
        valid_shared(crate::cap::mint_host_caps().files, &directory).unwrap(),
        "sticky directory"
    );
    let file = root.path().join("file");
    std::fs::write(&file, "x").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o1777)).unwrap();
    assert!(
        !valid_shared(crate::cap::mint_host_caps().files, &file).unwrap(),
        "a sticky file is not a trash"
    );
    assert!(!valid_shared(
        crate::cap::mint_host_caps().files,
        &root.path().join("missing")
    )
    .unwrap());
}

#[test]
fn a_private_directory_is_created_0700_with_its_parents_and_reused() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("a").join("b").join("trash");
    private_directory(crate::cap::mint_host_caps().files, &path).unwrap();
    for directory in [&path, path.parent().unwrap()] {
        let mode = std::fs::metadata(directory).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{directory:?}");
    }
    private_directory(crate::cap::mint_host_caps().files, &path)
        .expect("an existing private directory is accepted");
}

#[test]
fn a_directory_others_can_use_is_not_a_private_trash() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let open = root.path().join("open");
    std::fs::create_dir(&open).unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        validate_private_directory(crate::cap::mint_host_caps().files, &open)
            .unwrap_err()
            .kind,
        FsFailureKind::Permission
    );
    assert_eq!(
        private_directory(crate::cap::mint_host_caps().files, &open)
            .unwrap_err()
            .kind,
        FsFailureKind::Permission
    );
    let file = root.path().join("file");
    std::fs::write(&file, "x").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        validate_private_directory(crate::cap::mint_host_caps().files, &file)
            .unwrap_err()
            .kind,
        FsFailureKind::Permission,
        "a file is not a directory"
    );
    assert_eq!(
        validate_private_directory(
            crate::cap::mint_host_caps().files,
            &root.path().join("missing")
        )
        .unwrap_err()
        .kind,
        FsFailureKind::Conflict
    );
}
