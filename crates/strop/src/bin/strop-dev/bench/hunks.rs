//! The gutter budget (#315): one character typed into a file of a
//! repository whose index holds 100,000 entries, to the refreshed signs.
//! The refresh on open reads the index; the ones after an edit reuse it.
//! Past the budget is an error.
//!
//! Needs `git`; the repository is the status scenario's.

use std::io;
use std::time::{Duration, Instant};

use strop_core::frontend_input::Key;

use super::status::{files, open, repository};
use super::{Drive, Fixture, Op, SETTLE};
use crate::editor::Editor;

const EDITS: usize = 40;

const REFRESH: Duration = Duration::from_millis(5);

/// The current buffer's signs are of its current text.
fn refreshed(editor: &Editor) -> bool {
    !editor.async_pending()
}

/// One key and the refresh it starts.
fn press(drive: &mut Drive, key: Key) -> io::Result<Duration> {
    let started = Instant::now();
    drive.key(key)?;
    drive.wait_until(SETTLE, refreshed)?;
    Ok(started.elapsed())
}

pub(super) fn run() -> io::Result<()> {
    let fixture = Fixture::new("hunks")?;
    let (repo, generated) = repository(&fixture)?;
    let mut drive = open(&repo)?;

    // opening the file ran the first refresh, which read the index; `O`
    // opens a line above the first
    press(&mut drive, Key::Char('O'))?;
    let mut edit = Op::new("edit");
    for _ in 0..EDITS {
        edit.samples.push(press(&mut drive, Key::Char('x'))?);
    }
    if drive.editor.sign_at(1).is_none() {
        return Err(io::Error::other("the typed line has no gutter sign"));
    }

    println!(
        "hunks ({} index entries, generated in {:.1} s)",
        files(),
        generated.as_secs_f64()
    );
    edit.report();
    super::find::within(&edit, REFRESH)
}
