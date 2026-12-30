//! The symbols budgets (0099 §7) and the breadcrumb's (0107 §10.5).
//! Like the find scenarios, this one fails: an operation past its budget
//! is an error.
//!
//! A generated Rust file of 15,400 lines and 2,800 declarations, with no
//! language server — the syntax outline, so the scenario is hermetic. It
//! is driven through the recorded-action path the terminal and the
//! headless driver use, because that is where the after-event work that
//! fetches symbols ahead of the key runs.

use super::Bench;
use std::io;
use std::time::Duration;

use strop_core::frontend_input::Key;
use strop_core::Buffer;
use strop_picker::Kind;

use super::{Drive, Fixture, SETTLE};
use crate::editor::io::OpenIntent;
use crate::editor::Editor;
use crate::{Delivery, Session};

const OPEN_KEPT: Duration = Duration::from_millis(10);
const KEY_DURING_BUILD: Duration = Duration::from_millis(5);
/// What the breadcrumb adds to a motion's frame: the lookup at the cursor.
const SCOPE_LOOKUP: Duration = Duration::from_micros(200);
/// A typed character while the index is carried through the edit.
const KEY_WHILE_CARRIED: Duration = Duration::from_millis(5);
/// One character of a `kind:` value on the kept list (0109): the
/// filter runs in the ranking pass, never on the input thread.
const FILTER_KEY: Duration = Duration::from_millis(5);

/// 700 × (a struct, an impl with two methods, a free function).
fn source() -> String {
    let mut text = String::new();
    for index in 0..700 {
        text.push_str(&format!(
            "pub struct Thing{index} {{\n    pub a: u32,\n    pub b: String,\n}}\n\n\
             impl Thing{index} {{\n    pub fn new(a: u32) -> Self {{\n        Self {{ a, b: String::new() }}\n    }}\n    \
             pub fn total(&self, x: u32) -> u32 {{\n        let mut sum = self.a;\n        for k in 0..x {{\n            \
             sum = sum.wrapping_add(k * {index});\n        }}\n        sum\n    }}\n}}\n\n\
             pub fn free_{index}(x: u32) -> u32 {{\n    x + {index}\n}}\n\n"
        ));
    }
    text
}

/// One key: the event, whatever is already queued, a frame.
fn turn(drive: &mut Drive, key: Key) -> io::Result<()> {
    drive.key(key)
}

/// Handle events as they arrive until `done`; parks on the channel.
fn pump(drive: &mut Drive, done: impl Fn(&Editor) -> bool) -> io::Result<()> {
    drive.wait_until(SETTLE, done)
}

fn ranked(editor: &Editor) -> bool {
    editor
        .picker()
        .is_some_and(|glue| glue.rank_pending.is_none())
}

fn symbols_listed(editor: &Editor) -> bool {
    editor.picker().is_some_and(|glue| {
        glue.picker.kind == Kind::Symbols
            && glue.rank_pending.is_none()
            && !glue.picker.rows.is_empty()
    })
}

pub(super) fn run(bench: &Bench) -> io::Result<()> {
    let fixture = Fixture::new("symbols")?;
    let path = fixture.write("big.rs", &source())?;
    let mut drive = Drive::new(
        bench,
        Editor::new_in(Buffer::from_text(""), fixture.dir.clone()),
        120,
        40,
    )?;
    drive
        .editor_mut()
        .request_open(path, OpenIntent::Switch { readonly: false });
    drive.settle(SETTLE)?;
    drive.session.set_delivery(Delivery::Recorded);

    let mut build = bench.op("build");
    let mut open_kept = bench.op("open_kept");
    let mut open_after_edit = bench.op("open_edited");
    let mut key_during = bench.op("key_in_build");

    // the first turn after the open starts the build
    build.try_time(|| {
        turn(&mut drive, Key::Esc)?;
        drive.settle(SETTLE)
    })?;

    for _ in 0..20 {
        let started = bench.now();
        turn(&mut drive, Key::Char(' '))?;
        turn(&mut drive, Key::Char('s'))?;
        pump(&mut drive, symbols_listed)?;
        open_kept.samples.push(started.elapsed());
        drive.settle(SETTLE)?;
        turn(&mut drive, Key::Esc)?;
        turn(&mut drive, Key::Esc)?;
        if drive.editor_mut().picker().is_some() {
            return Err(io::Error::other("the symbols picker did not close"));
        }
    }

    // 0109: a filter typed into the kept list; the key's turn is input
    // and a frame, the rows follow from the ranking pass
    let mut filter_key = bench.op("filter_key");
    for _ in 0..10 {
        turn(&mut drive, Key::Char(' '))?;
        turn(&mut drive, Key::Char('s'))?;
        pump(&mut drive, symbols_listed)?;
        for c in "kind:".chars() {
            turn(&mut drive, Key::Char(c))?;
        }
        for c in "func".chars() {
            filter_key.try_time(|| turn(&mut drive, Key::Char(c)))?;
            pump(&mut drive, ranked)?;
        }
        if drive
            .editor_mut()
            .picker()
            .is_none_or(|glue| glue.picker.rows.is_empty())
        {
            return Err(io::Error::other("kind:func kept no rows"));
        }
        turn(&mut drive, Key::Esc)?;
        turn(&mut drive, Key::Esc)?;
    }

    for _ in 0..10 {
        // an edit: the kept list is for another revision now, and the
        // turn that ends the edit starts a new build
        turn(&mut drive, Key::Char('x'))?;
        // (a key can be deferred behind path resolution; wait for the
        // build it causes rather than assuming the same turn)
        drive.wait_session(SETTLE, Session::pending)?;
        // a key while that build runs must not wait for it
        key_during.try_time(|| turn(&mut drive, Key::Char('l')))?;
        if !drive.session.pending() {
            return Err(io::Error::other(
                "the build ended before the key that was to overlap it",
            ));
        }
        // a press now adopts the build: rows when it lands
        let started = bench.now();
        turn(&mut drive, Key::Char(' '))?;
        turn(&mut drive, Key::Char('s'))?;
        pump(&mut drive, symbols_listed)?;
        open_after_edit.samples.push(started.elapsed());
        drive.settle(SETTLE)?;
        turn(&mut drive, Key::Esc)?;
        turn(&mut drive, Key::Esc)?;
    }

    // 0107: the breadcrumb on the row while the cursor moves, and the
    // index carried through typing
    let mut motion = bench.op("scope_motion");
    let mut lookup = bench.op("scope_lookup");
    let mut carried = bench.op("key_carried");
    let mut switch = bench.op("scope_switch");
    drive.settle(SETTLE)?;
    for _ in 0..300 {
        motion.try_time(|| turn(&mut drive, Key::Char('j')))?;
        let started = bench.now();
        let shown = drive
            .editor_mut()
            .scope_path()
            .map(|path| path.names().count());
        lookup.samples.push(started.elapsed());
        if shown.is_none() {
            return Err(io::Error::other("no breadcrumb for the outlined file"));
        }
    }
    turn(&mut drive, Key::Char('o'))?;
    pump(&mut drive, |editor| {
        editor.mode() == crate::editor::Mode::Insert
    })?;
    for _ in 0..100 {
        carried.try_time(|| turn(&mut drive, Key::Char('y')))?;
    }
    turn(&mut drive, Key::Esc)?;
    drive.settle(SETTLE)?;
    // a buffer switch away and back: one index build on the way back
    for _ in 0..10 {
        turn(&mut drive, Key::CtrlCaret)?;
        drive.settle(SETTLE)?;
        switch.try_time(|| {
            turn(&mut drive, Key::CtrlCaret)?;
            drive.settle(SETTLE)
        })?;
    }

    println!("symbols (15,400 lines, 2,800 declarations, syntax outline)");
    for op in [
        &build,
        &open_kept,
        &filter_key,
        &key_during,
        &open_after_edit,
        &motion,
        &lookup,
        &carried,
        &switch,
    ] {
        op.report();
    }
    super::find::within(&open_kept, OPEN_KEPT)?;
    super::find::within(&filter_key, FILTER_KEY)?;
    super::find::within(&key_during, KEY_DURING_BUILD)?;
    super::find::within(&lookup, SCOPE_LOOKUP)?;
    super::find::within(&carried, KEY_WHILE_CARRIED)
}
