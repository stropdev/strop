//! The status budgets (plan 2026-11-28 D6, #314): `Space g g` on a
//! generated repository of 100,000 committed files, clean and with ten
//! files changed, to the list with every row's `+N -M` counted. Past a
//! budget is an error.
//!
//! Needs `git` (the repository is written with `git fast-import`).

use super::Bench;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use strop_core::frontend_input::Key;
use strop_core::Buffer;

use super::git::git;
use super::{Drive, Fixture, Op, SETTLE};
use crate::editor::io::OpenIntent;
use crate::editor::Editor;

fn dirs(bench: &Bench) -> usize {
    bench.scaled(1_000, 20)
}
const PER_DIR: usize = 100;
pub(super) fn files(bench: &Bench) -> usize {
    dirs(bench) * PER_DIR
}
const CHANGED: usize = 10;
const SAMPLES: usize = 10;

const CLEAN: Duration = Duration::from_millis(400);
const TEN_CHANGED: Duration = Duration::from_millis(400);

pub(super) fn path(n: usize) -> String {
    format!("src/d{:03}/f{:02}.txt", n / PER_DIR, n % PER_DIR)
}

/// One commit holding every file: a few lines each.
fn tree(bench: &Bench) -> Vec<u8> {
    let message = "base\n";
    let mut out = format!(
        "commit refs/heads/main\n\
         committer C O Mitter <c@example.com> 1500000000 +0000\n\
         data {}\n{message}",
        message.len()
    )
    .into_bytes();
    for n in 0..files(bench) {
        let body = format!("file {n}\nsecond line\nthird line\n");
        out.extend_from_slice(
            format!("M 100644 inline {}\ndata {}\n{body}\n", path(n), body.len()).as_bytes(),
        );
    }
    out
}

/// Whether the open status buffer holds a snapshot with its counts.
fn counted(editor: &Editor) -> bool {
    editor
        .status_view()
        .is_some_and(|view| view.loaded && view.stats.len() == view.tree.entries.len())
}

/// One `Space g g` to the counted list, then the buffer is closed.
/// Returns the time and the number of rows listed.
fn press(bench: &Bench, drive: &mut Drive) -> io::Result<(Duration, usize)> {
    let started = bench.now();
    for key in [Key::Char(' '), Key::Char('g'), Key::Char('g')] {
        drive.key(key)?;
    }
    drive.wait_until(SETTLE, counted)?;
    drive.settle(SETTLE)?;
    let took = started.elapsed();
    let rows = drive
        .editor_mut()
        .status_view()
        .map_or(0, |view| view.tree.entries.len());
    drive.key(Key::Char('q'))?;
    if drive.editor_mut().status_view().is_some() {
        return Err(io::Error::other("the status buffer did not close"));
    }
    Ok((took, rows))
}

fn measure(bench: &Bench, drive: &mut Drive, name: &'static str, rows: usize) -> io::Result<Op> {
    let mut op = bench.op(name);
    // one unmeasured press reads the tree into the page cache
    press(bench, drive)?;
    for _ in 0..SAMPLES {
        let (took, listed) = press(bench, drive)?;
        if listed != rows {
            return Err(io::Error::other(format!(
                "{name}: {listed} rows listed, {rows} expected"
            )));
        }
        op.samples.push(took);
    }
    Ok(op)
}

/// A repository of [`files`] committed files, checked out, its index
/// settled; returns its root and how long it took to write.
pub(super) fn repository(bench: &Bench, fixture: &Fixture) -> io::Result<(PathBuf, Duration)> {
    let repo = fixture.dir.join("repo");
    fixture.files.create_dir_all(&repo)?;
    let generated = bench.now();
    git(bench, &repo, &["init", "-q", "-b", "main"], None)?;
    git(
        bench,
        &repo,
        &["fast-import", "--quiet"],
        Some(&tree(bench)),
    )?;
    git(bench, &repo, &["reset", "-q", "--hard", "main"], None)?;
    // a settled index, as a repository someone works in has
    git(bench, &repo, &["update-index", "-q", "--refresh"], None)?;
    Ok((repo, generated.elapsed()))
}

/// An editor on the repository's first file, discovery settled.
pub(super) fn open(bench: &Bench, repo: &Path) -> io::Result<Drive> {
    let mut editor = Editor::new_in(Buffer::from_text(""), repo.to_path_buf());
    editor.set_state_dir(None);
    let mut drive = Drive::new(bench, editor, 120, 40)?;
    drive
        .editor_mut()
        .request_open(repo.join(path(0)), OpenIntent::Switch { readonly: false });
    drive.settle(SETTLE)?;
    drive.wait_until(SETTLE, |editor| editor.git().is_some())?;
    Ok(drive)
}

pub(super) fn run(bench: &Bench) -> io::Result<()> {
    let fixture = Fixture::new(bench, "status")?;
    let (repo, generated) = repository(bench, &fixture)?;
    let mut drive = open(bench, &repo)?;
    let clean = measure(bench, &mut drive, "clean", 0)?;
    for n in 0..CHANGED {
        let file = repo.join(path(n * files(bench) / CHANGED));
        let mut text = bench.caps.files.read_to_string(&file)?;
        text.push_str("one more line\n");
        bench.caps.files.write(&file, text)?;
    }
    let changed = measure(bench, &mut drive, "ten_changed", CHANGED)?;

    println!(
        "status ({} files, generated in {:.1} s)",
        files(bench),
        generated.as_secs_f64()
    );
    clean.report();
    changed.report();
    super::find::within(&clean, CLEAN)?;
    super::find::within(&changed, TEN_CHANGED)
}
