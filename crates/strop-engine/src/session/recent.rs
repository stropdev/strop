//! A project's frecent files, stored beside its session under the same
//! project key and the same private, atomic publication (0093 §3.4).
//! Names and counts only — never contents. A separate file because its
//! lifetime differs: a session is replaced by each capture, this record
//! accumulates, and reading it at startup must not parse undo history.
use super::{persistence, SessionError};
use crate::editor::RecentFiles;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// The version of the recent-files file, written first in it. Version 1 is
/// the first that carries one; a file without it is version 0, same shape.
const FORMAT: u32 = 1;

#[tauten::persisted]
#[derive(Serialize, Deserialize)]
struct Stored<'a> {
    #[serde(default)]
    version: u32,
    #[serde(flatten)]
    recent: Cow<'a, RecentFiles>,
}

pub(super) fn path(base_dir: Option<&Path>, cwd: &Path) -> Option<PathBuf> {
    Some(
        base_dir?
            .join("strop")
            .join("recent")
            .join(format!("{}.json", super::project_key(cwd))),
    )
}

/// Missing state is an empty record, not an error.
pub fn load(
    fs: &dyn strop_core::fs::LocalFsPort,
    base_dir: Option<&Path>,
    cwd: &Path,
) -> Result<RecentFiles, SessionError> {
    let Some(path) = path(base_dir, cwd) else {
        return Ok(RecentFiles::default());
    };
    let bytes = match persistence::read(fs, &path) {
        Ok(bytes) => bytes,
        Err(SessionError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(RecentFiles::default())
        }
        Err(error) => return Err(error),
    };
    persistence::check_version(&path, &bytes, FORMAT)?;
    let Stored { recent, .. } = serde_json::from_slice(&bytes)?;
    let recent = recent.into_owned();
    recent.validate().map_err(SessionError::Invalid)?;
    Ok(recent)
}

pub(super) fn store(
    fs: &dyn strop_core::fs::LocalFsPort,
    path: &Path,
    recent: &RecentFiles,
) -> Result<(), SessionError> {
    let stored = Stored {
        version: FORMAT,
        recent: Cow::Borrowed(recent),
    };
    persistence::write(fs, path, &stored, FORMAT)
}
