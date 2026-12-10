//! Reading the log through [`GitExec`].

use std::ffi::OsString;
use std::path::Path;

use strop_core::worker::CancelToken;
use strop_git::log::*;

use crate::exec::GitExec;

/// Where a history read runs and how it reports.
pub struct HistoryRead<'a> {
    pub exec: &'a GitExec<'a>,
    pub cancel: &'a CancelToken,
    /// The most commits to list.
    pub max: usize,
    /// A file's history instead of the whole log.
    pub file: Option<&'a Path>,
    /// A line range of that file (`git log -L`).
    pub range: Option<(usize, usize)>,
}

/// The whole log, a file's history or a line range's, streamed: `sink`
/// gets the rows in git's order as they are parsed.
pub fn read_history(
    read: &HistoryRead<'_>,
    mut sink: impl FnMut(Vec<LogRow>),
) -> Result<(), String> {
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
        (None, Some(_)) => return Err("-L needs a file".into()),
    }
    let mut records = LogRecords::new(ranged);
    read.exec
        .stream_records("git log", &argv, read.cancel, |bytes| {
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
pub fn history(read: &HistoryRead<'_>) -> Result<Vec<LogRow>, String> {
    let mut rows = Vec::new();
    read_history(read, |page| rows.extend(page))?;
    Ok(rows)
}

#[cfg(test)]
mod tests;
