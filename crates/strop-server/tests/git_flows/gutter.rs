//! The gutter's worker: one thread for every refresh, the ticket rules
//! unchanged, and a shutdown that ends it.

use std::time::{Duration, Instant};

use strop_engine::editor::test_support::git::{fixture, pump_hunks};
use strop_engine::view::hunks::Sign;

/// Edits faster than the worker answers: each refresh supersedes the
/// last, the queued ones end cancelled, and only the newest revision's
/// signs are published.
#[test]
fn a_superseded_refresh_never_publishes() {
    crate::real_git();
    let (_dir, mut e) = fixture();
    pump_hunks(&mut e);
    for line in ["fn c() {}", "fn d() {}", "fn e() {}"] {
        e.feed_text("Go");
        e.feed_text(line);
        e.feed_text("<esc>");
        e.seam_refresh_hunks();
    }
    pump_hunks(&mut e);
    let revision = e.doc(e.first_doc()).buf().revision();
    assert_eq!(
        e.seam_hunk_revision(),
        Some(revision),
        "not settled on the newest revision"
    );
    for line in 3..=5 {
        assert_eq!(e.sign_at(line), Some(Sign::Add), "line {line}");
    }
}

/// Closing the editor with a refresh queued ends the worker well inside
/// the jobs budget: past its join wait, the drop would take two seconds.
#[test]
fn shutdown_ends_the_worker() {
    crate::real_git();
    let (_dir, mut e) = fixture();
    pump_hunks(&mut e);
    e.feed_text("Gofn c() {}<esc>");
    e.seam_refresh_hunks();
    let started = Instant::now();
    drop(e);
    assert!(started.elapsed() < Duration::from_secs(2));
}
