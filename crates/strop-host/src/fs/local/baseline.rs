//! What a save requires of the file it replaces, checked when the save is prepared and again
//! when it takes effect. The baseline is the editor's frozen evidence, never re-observed.
use super::*;

/// Only a regular file with one name can be replaced.
pub(super) fn replaceable(observed: Option<&Observation>) -> Result<(), FsFailure> {
    let Some(observed) = observed else {
        return Ok(());
    };
    if observed.kind != EntryKind::File {
        return Err(failure(
            FsFailureKind::Unsupported,
            "store replaces only regular files",
        ));
    }
    if observed.links != Some(1) {
        return Err(failure(
            FsFailureKind::Unsupported,
            "hard-linked file mutation requires explicit alias handling",
        ));
    }
    Ok(())
}

/// The file is still the object that was admitted for editing.
pub(super) fn same_object(
    policy: &StorePolicy,
    observed: Option<&Observation>,
) -> Result<(), FsFailure> {
    if policy.baseline_object.is_none()
        || observed.and_then(|value| value.identity) == policy.baseline_object
    {
        return Ok(());
    }
    let detail = if observed.is_none() {
        "stored baseline file disappeared"
    } else {
        "stored file identity changed since edit admission"
    };
    Err(failure(FsFailureKind::Conflict, detail))
}

/// The conflict contract of `:w`: a new name is free, an old one unmoved. `:w!` waives it.
pub(super) fn unmoved(
    policy: &StorePolicy,
    observed: Option<&Observation>,
) -> Result<(), FsFailure> {
    let detail = if policy.force {
        return Ok(());
    } else if policy.expect_absent {
        if observed.is_none() {
            return Ok(());
        }
        "file exists — :w! to overwrite"
    } else if observed.is_none() && policy.baseline.is_some() {
        "stored baseline file disappeared"
    } else if observed.and_then(|value| value.modified) != policy.baseline {
        "file changed on disk — :w! to force"
    } else {
        return Ok(());
    };
    Err(failure(FsFailureKind::Conflict, detail))
}

/// The bytes the destination must still hold, unless the save is forced or makes a new name.
pub(super) fn expected_bytes(policy: &StorePolicy) -> Option<[u8; 32]> {
    policy
        .baseline_content
        .filter(|_| !policy.force && !policy.expect_absent)
}
