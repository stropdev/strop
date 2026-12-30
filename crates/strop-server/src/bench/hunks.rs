//! The gutter budget (#315): one character typed into a file of a
//! repository whose index holds 100,000 entries, to the refreshed signs.
//! The refresh on open reads the index; the ones after an edit reuse it.
//! Past the budget is an error.
//!
//! Needs `git`; the repository is the status scenario's.

use super::Bench;
use std::io;
use std::time::Duration;

use strop_core::frontend_input::Key;

use super::status::{files, open, repository};
use super::{Drive, Fixture, SETTLE};

const EDITS: usize = 40;

const REFRESH: Duration = Duration::from_millis(5);

/// One key and the refresh it starts.
fn press(bench: &Bench, drive: &mut Drive, key: Key) -> io::Result<Duration> {
    let started = bench.now();
    drive.key(key)?;
    // the current buffer's signs are of its current text
    drive.settle(SETTLE)?;
    Ok(started.elapsed())
}

pub(super) fn run(bench: &Bench) -> io::Result<()> {
    let fixture = Fixture::new(bench, "hunks")?;
    let (repo, generated) = repository(bench, &fixture)?;
    let mut drive = open(bench, &repo)?;

    // opening the file ran the first refresh, which read the index; `O`
    // opens a line above the first
    press(bench, &mut drive, Key::Char('O'))?;
    let mut edit = bench.op("edit");
    for _ in 0..EDITS {
        edit.samples.push(press(bench, &mut drive, Key::Char('x'))?);
    }
    if drive.editor_mut().sign_at(1).is_none() {
        return Err(io::Error::other("the typed line has no gutter sign"));
    }

    println!(
        "hunks ({} index entries, generated in {:.1} s)",
        files(bench),
        generated.as_secs_f64()
    );
    edit.report();
    super::find::within(&edit, REFRESH)
}
