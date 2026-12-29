//! Private metadata only: successful endpoint/directory choices, never contents,
//! credentials or permission to reconnect. All functions run on an I/O worker.
use super::{persistence, SessionError};
use serde::{Deserialize, Serialize};
use std::path::Path;
use strop_core::workspace::RemoteFile;

pub(crate) const RETAINED: usize = 32;

/// The version of the destinations file, written first in it. Version 1 is
/// the first that carries one; version 0 is the bare list it replaced.
const FORMAT: u32 = 1;

#[tauten::persisted]
#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    destinations: Vec<RemoteFile>,
}

pub(crate) fn load(
    fs: &dyn strop_core::fs::LocalFsPort,
    base: &Path,
) -> Result<Vec<RemoteFile>, SessionError> {
    let path = base.join("strop/remote-destinations.json");
    let bytes = match persistence::read(fs, &path) {
        Ok(bytes) => bytes,
        Err(SessionError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Vec::new())
        }
        Err(error) => return Err(error),
    };
    let entries: Vec<RemoteFile> = if persistence::check_version(&path, &bytes, FORMAT)? == 0 {
        serde_json::from_slice(&bytes)?
    } else {
        serde_json::from_slice::<Stored>(&bytes)?.destinations
    };
    if entries.len() > RETAINED {
        return Err(SessionError::Invalid(
            "remote destination history exceeds its retention bound".into(),
        ));
    }
    Ok(entries)
}

pub(crate) fn remember(
    fs: &dyn strop_core::fs::LocalFsPort,
    base: &Path,
    directory: RemoteFile,
) -> Result<(), SessionError> {
    let mut entries = load(fs, base)?;
    entries.retain(|entry| entry.endpoint() != directory.endpoint());
    entries.insert(0, directory);
    entries.truncate(RETAINED);
    let stored = Stored {
        version: FORMAT,
        destinations: entries,
    };
    persistence::write(
        fs,
        &base.join("strop/remote-destinations.json"),
        &stored,
        FORMAT,
    )
}
