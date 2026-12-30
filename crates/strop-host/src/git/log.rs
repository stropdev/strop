//! Reading the log through [`Runner`].

use crate::cap::HostCaps;
use std::ffi::OsString;

use strop_git::log::*;

use crate::git::exec::Runner;
use strop_git::{HistoryRead, ReadError};

/// The whole log, a file's history or a line range's, streamed: `sink`
/// gets the rows in git's order as they are parsed.
pub fn read_history(
    read: &HistoryRead<'_>,
    caps: &HostCaps,
    mut sink: impl FnMut(Vec<LogRow>),
) -> Result<(), ReadError> {
    let ranged = read.range.is_some();
    // file operands pass as OsStr: a non-UTF8 tracked filename must
    // reach git byte-for-byte, not via a lossy display() rendering
    let mut argv: Vec<OsString> = vec![
        "log".into(),
        format!("--format={RECORD}{FIELDS}").into(),
        "-n".into(),
        read.max.to_string().into(),
    ];
    match (read.file, read.range) {
        (Some(f), Some((a, b))) => {
            // -L embeds the path in one argument; compose the OsString
            // instead of formatting through display()
            let mut spec = OsString::from(format!("-L{a},{b}:"));
            spec.push(f);
            argv.push(spec);
        }
        (Some(f), None) => {
            argv.push("--graph".into());
            argv.push("--".into());
            argv.push(f.as_os_str().into());
        }
        (None, None) => argv.push("--graph".into()),
        (None, Some(_)) => return Err(ReadError::RangeNeedsFile),
    }
    let mut records = LogRecords::new(ranged);
    let runner = Runner {
        exec: read.exec,
        clock: caps.clock,
        programs: &caps.programs,
    };
    runner.stream_records("git log", &argv, read.cancel, |bytes| {
        let rows = records.push(bytes);
        if !rows.is_empty() {
            sink(rows);
        }
    })?;
    if let Some(row) = records.finish() {
        sink(vec![row]);
    }
    Ok(())
}

/// [`read_history`] collected into one list.
pub fn history(read: &HistoryRead<'_>, caps: &HostCaps) -> Result<Vec<LogRow>, ReadError> {
    let mut rows = Vec::new();
    read_history(read, caps, |page| rows.extend(page))?;
    Ok(rows)
}

#[cfg(test)]
mod tests;
