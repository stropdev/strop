//! Reading the log through [`Runner`].

use crate::cap::HostCaps;
use std::ffi::OsString;

use strop_git::log::*;

use crate::git::exec::Runner;
use strop_git::{GitExecError, HistoryEnd, HistoryRead, ReadError};

/// The whole log, a file's history or a line range's, streamed: `sink`
/// gets the rows in git's order as they are parsed. A walk that git cut
/// short is read once more, and the rows it missed follow the ones already
/// handed over.
pub fn read_history(
    read: &HistoryRead<'_>,
    caps: &HostCaps,
    mut sink: impl FnMut(Vec<LogRow>),
) -> Result<HistoryEnd, ReadError> {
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
    let runner = Runner {
        exec: read.exec,
        clock: caps.clock,
        programs: &caps.programs,
    };
    let mut shown = Vec::new();
    let end = walk(&runner, &argv, read, |rows| {
        shown.extend_from_slice(&rows);
        sink(rows);
    })?;
    if end == HistoryEnd::Whole {
        return Ok(end);
    }
    let mut again = Vec::new();
    match walk(&runner, &argv, read, |rows| again.extend(rows)) {
        // rows are only ever appended: a second walk that does not start with
        // the rows on screen cannot complete them
        Ok(end) if again.starts_with(&shown) => {
            let missed = again.split_off(shown.len());
            if !missed.is_empty() {
                sink(missed);
            }
            Ok(end)
        }
        Err(
            error @ ReadError::Exec {
                error: GitExecError::Cancelled,
                ..
            },
        ) => Err(error),
        Ok(_) | Err(_) => Ok(HistoryEnd::CutShort),
    }
}

/// One `git log`, its rows as they are parsed. git 2.54 can lose an object
/// to its own background repack, say `error: Could not read <sha>`, stop
/// there and still exit zero (#1211).
fn walk(
    runner: &Runner<'_>,
    argv: &[OsString],
    read: &HistoryRead<'_>,
    mut sink: impl FnMut(Vec<LogRow>),
) -> Result<HistoryEnd, ReadError> {
    let mut records = LogRecords::new(read.range.is_some());
    let stderr = runner.stream_records("git log", argv, read.cancel, |bytes| {
        let rows = records.push(bytes);
        if !rows.is_empty() {
            sink(rows);
        }
    })?;
    if let Some(row) = records.finish() {
        sink(vec![row]);
    }
    let failed = stderr
        .split(|byte| *byte == b'\n')
        .any(|line| line.starts_with(b"error:"));
    Ok(if failed {
        HistoryEnd::CutShort
    } else {
        HistoryEnd::Whole
    })
}

/// [`read_history`] collected into one list.
pub fn history(read: &HistoryRead<'_>, caps: &HostCaps) -> Result<Vec<LogRow>, ReadError> {
    let mut rows = Vec::new();
    read_history(read, caps, |page| rows.extend(page))?;
    Ok(rows)
}

#[cfg(test)]
mod tests;
