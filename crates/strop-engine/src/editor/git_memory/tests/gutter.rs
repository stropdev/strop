//! The gutter's worker: one thread for every refresh, the ticket rules
//! unchanged, and a shutdown that ends it.

use std::time::{Duration, Instant};

use crate::editor::test_support::git::{fixture, pump_hunks};
use strop_core::worker::Load;
use strop_paint::hunks::Sign;

/// Edits faster than the worker answers: each refresh supersedes the
/// last, the queued ones end cancelled, and only the newest revision's
/// signs are published.
#[test]
fn a_superseded_refresh_never_publishes() {
    let (_dir, mut e) = fixture();
    pump_hunks(&mut e);
    for line in ["fn c() {}", "fn d() {}", "fn e() {}"] {
        e.feed_text("Go");
        e.feed_text(line);
        e.feed_text("<esc>");
        e.refresh_hunks();
    }
    pump_hunks(&mut e);
    let revision = e.doc(e.first_doc()).buf().revision();
    match &e.hunk_load {
        Load::Ready(key) => assert_eq!(key.revision, revision),
        other => panic!("not settled on the newest revision: {other:?}"),
    }
    for line in 3..=5 {
        assert_eq!(e.sign_at(line), Some(Sign::Add), "line {line}");
    }
}

/// Closing the editor with a refresh queued ends the worker well inside
/// the jobs budget: past its join wait, the drop would take two seconds.
#[test]
fn shutdown_ends_the_worker() {
    let (_dir, mut e) = fixture();
    pump_hunks(&mut e);
    e.feed_text("Gofn c() {}<esc>");
    e.refresh_hunks();
    let started = Instant::now();
    drop(e);
    assert!(started.elapsed() < Duration::from_secs(2));
}
