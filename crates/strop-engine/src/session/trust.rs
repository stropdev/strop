//! Project command trust uses the same private, lossless state boundary.
use super::{persistence, SessionError};
use crate::files::FileTarget;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The version of the trust list, written first in it. Version 1 is the
/// first that carries one; version 0 is the bare list it replaced.
const FORMAT: u32 = 1;

#[tauten::persisted]
#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    projects: Vec<FileTarget>,
}

fn path(base: Option<&Path>) -> Option<PathBuf> {
    base.map(|base| base.join("strop").join("trusted-projects"))
}

fn load(
    fs: &dyn strop_core::fs::LocalFsPort,
    path: &Path,
) -> Result<Vec<FileTarget>, SessionError> {
    let bytes = match persistence::read(fs, path) {
        Ok(bytes) => bytes,
        Err(SessionError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Vec::new())
        }
        Err(error) => return Err(error),
    };
    if persistence::check_version(path, &bytes, FORMAT)? == 0 {
        return Ok(serde_json::from_slice(&bytes)?);
    }
    let stored: Stored = serde_json::from_slice(&bytes)?;
    Ok(stored.projects)
}

pub fn is_trusted(
    fs: &dyn strop_core::fs::LocalFsPort,
    base: Option<&Path>,
    root: &Path,
) -> Result<bool, SessionError> {
    let Some(path) = path(base) else {
        return Ok(false);
    };
    Ok(load(fs, &path)?
        .iter()
        .any(|entry| matches!(entry, FileTarget::Local(path) if path == root)))
}

pub fn trust(
    fs: &dyn strop_core::fs::LocalFsPort,
    base: Option<&Path>,
    root: &Path,
) -> Result<(), SessionError> {
    strop_core::path_serde::validate(root)?;
    save(fs, base, FileTarget::Local(root.to_owned()))
}

fn save(
    fs: &dyn strop_core::fs::LocalFsPort,
    base: Option<&Path>,
    target: FileTarget,
) -> Result<(), SessionError> {
    let path = path(base).ok_or_else(|| {
        SessionError::Invalid("state directory unavailable; trust was not saved".into())
    })?;
    let mut entries = load(fs, &path)?;
    if !entries.contains(&target) {
        entries.push(target);
        let stored = Stored {
            version: FORMAT,
            projects: entries,
        };
        persistence::write(fs, &path, &stored, FORMAT)?;
    }
    Ok(())
}
