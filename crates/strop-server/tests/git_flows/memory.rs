use strop_core::frontend_input::Key;
use strop_engine::editor::test_support::git::{
    fixture, git_out, multi_file_fixture, pump, pump_ready, settle,
};
use strop_engine::editor::{GitJob, Surface};
use strop_git::log::LogRow;
use strop_git::LineOrigin;

#[test]
fn commit_browser_dives_to_delta() {
    crate::real_git();
    let (_d, mut e) = fixture();
    e.seam_open_log(false);
    pump(&mut e);
    let text = e.buf().text().to_string();
    assert!(text.contains("add b"), "{text}");
    assert!(text.contains("first"), "{text}");
    assert!(e.buf().readonly, "browser is a readonly real buffer");

    // motions work on the surface
    e.feed_text("j");
    // Enter on a commit row → changed files (the dive fetches async)
    e.feed_text("k");
    e.feed(Key::Enter);
    settle(&mut e, |e| {
        matches!(e.surface(), Some(Surface::ChangedFiles { .. }))
    });
    // the commit's words, then each file's letter and path (0100 §4.4)
    let text = e.buf().text().to_string();
    assert!(text.starts_with("commit "), "{text}");
    assert!(text.ends_with("\nadd b\n\nFiles\nM f.rs\n"), "{text}");
    let Some(Surface::ChangedFiles { files, .. }) = e.surface() else {
        panic!("changed files");
    };
    let commit = files.summary();
    assert_eq!(
        (commit.subject.as_str(), commit.author.as_str()),
        ("add b", "t")
    );
    assert!(commit.body.is_empty() && commit.time > 0);
    assert_eq!(files[0].status, strop_git::memory::FileStatus::Modified);
    assert_eq!((files[0].added, files[0].binary), (1, false));
    // the view opens on its first file; yy yanks its letter and path
    assert_eq!(e.buf().line_of(e.head()), 4);
    e.feed_text("yy");
    assert_eq!(e.register(None).text, "M f.rs\n");

    // Enter on the file row → the diff surface
    e.feed(Key::Enter);
    settle(&mut e, |e| {
        matches!(e.surface(), Some(Surface::Diff { .. }))
    });
    let text = e.buf().text().to_string();
    assert!(text.contains("fn b() {}"), "{text}");
    assert!(
        text.starts_with("f.rs\n"),
        "the heading row is the file: {text}"
    );
    assert!(!text.contains("diff --git"), "no raw patch noise: {text}");
    assert!(text.contains("@@ -1,1 +1,2 @@"), "hunk header row: {text}");

    // edits refuse, q climbs out
    e.feed_text("x");
    assert!(e.message().contains("readonly"));
    e.feed_text("q");
    assert!(matches!(e.surface(), Some(Surface::ChangedFiles { .. })));
}

#[test]
fn diff_surface_rows_carry_line_numbers() {
    crate::real_git();
    let (_d, mut e) = fixture();
    e.seam_open_log(false);
    pump(&mut e);
    e.feed_text("k"); // newest commit is row 0? feed j then k lands on 0
    e.feed(Key::Enter);
    settle(&mut e, |e| {
        matches!(e.surface(), Some(Surface::ChangedFiles { .. }))
    });
    e.feed_text("j");
    e.feed(Key::Enter);
    settle(&mut e, |e| {
        matches!(e.surface(), Some(Surface::Diff { .. }))
    });
    let Some(Surface::Diff { hunks, .. }) = e.surface() else {
        panic!("not a diff surface");
    };
    let h = &hunks[0];
    let ctx = h
        .lines
        .iter()
        .find(|l| l.origin == LineOrigin::Context)
        .expect("context line");
    assert_eq!((ctx.old_lineno, ctx.new_lineno), (Some(1), Some(1)));
    let add = h
        .lines
        .iter()
        .find(|l| l.origin == LineOrigin::Addition)
        .expect("addition");
    assert_eq!(add.new_lineno, Some(2));
}

#[test]
fn blame_card_shows_commit() {
    crate::real_git();
    let (_d, mut e) = fixture();
    settle(&mut e, |e| e.git().is_some());
    e.feed_text("j"); // line 2 (fn b)
    e.seam_blame_line();
    settle(&mut e, |e| e.seam_blame_card().is_some());
    let card = e.seam_blame_card().expect("blame card");
    assert_eq!(card.summary, "add b");
    assert_eq!(card.author, "t");
}

/// `Space g B` toggles a per-buffer gutter; Enter dives into the
/// cursor line's commit, positioned at its sha (0011 §3).
#[test]
fn blame_gutter_toggles_and_dives() {
    crate::real_git();
    let (dir, mut e) = fixture();
    let root = dir.path().to_path_buf();
    settle(&mut e, |e| e.git().is_some());
    e.feed_text(" gB");
    assert_eq!(e.seam_blame_gutter_count(), 1, "gutter on for the buffer");
    pump_ready(&mut e, |e| e.blame_gutter_for(e.first_doc()).is_some());
    let gutter = e
        .blame_gutter_for(e.first_doc())
        .expect("gutter data loaded");
    assert_eq!(gutter.lines.len(), 2, "one blame per file line");
    let target = git_out(&root, &["rev-parse", "HEAD~1"]);
    assert_eq!(gutter.lines[0].sha, target);
    assert_eq!(gutter.lines[1].sha, git_out(&root, &["rev-parse", "HEAD"]));

    // cursor on line 1 → Enter dives into "first", landing on its row
    e.feed(Key::Enter);
    pump_ready(&mut e, |e| {
        e.surface()
            .is_some_and(|s| matches!(s, Surface::CommitLog { rows, .. } if rows.iter().any(|row| row.sha() == Some(target.as_str()))))
    });
    assert!(
        matches!(e.surface(), Some(Surface::CommitLog { .. })),
        "dive opened the browser"
    );
    assert_eq!(
        e.buf().line_of(e.head()),
        1,
        "cursor on the first-commit row"
    );
    assert_eq!(e.view_top(), 1, "view positioned at the focused sha");
    let text = e.buf().text().to_string();
    assert!(text.contains("first"), "{text}");

    // q returns; the gutter survives; toggle off removes it
    e.feed_text("q");
    assert_eq!(
        e.seam_blame_gutter_count(),
        1,
        "gutter is per-buffer view state"
    );
    e.feed_text(" gB");
    assert_eq!(e.seam_blame_gutter_count(), 0, "second toggle turns it off");
    e.feed(Key::Enter);
    assert!(
        !matches!(e.surface(), Some(Surface::CommitLog { .. })),
        "Enter without a gutter stays inert"
    );
}

/// The gutter refuses to dive after edits (stale pairing) and falls
/// back to the single-line card (0011 §3).
#[test]
fn stale_gutter_falls_back_to_card() {
    crate::real_git();
    let (_d, mut e) = fixture();
    settle(&mut e, |e| e.git().is_some());
    e.feed_text(" gB");
    // settle the gutter AND the interim card request: both must be
    // terminal before the edit voids the pairing
    pump_ready(&mut e, |e| {
        e.blame_gutter_for(e.first_doc()).is_some() && e.seam_card_idle()
    });
    e.seam_clear_message();
    e.seam_clear_blame_card();
    // edit the buffer: line count changes, revision bumps. Save so
    // the disk-blame card can speak about the new line at all
    e.feed_text("o");
    e.feed_text("fn c() {}");
    e.feed(Key::Esc);
    e.feed_text(":w<cr>");
    pump_ready(&mut e, |e| !e.doc(e.first_doc()).buf().is_dirty());
    assert!(
        e.blame_gutter_for(e.first_doc()).is_none(),
        "edits void the line↔blame pairing"
    );
    e.seam_clear_blame_card();
    assert_eq!(
        e.buf().line_of(e.head()),
        1,
        "the inserted line remains current after saving"
    );
    e.feed(Key::Enter);
    assert!(
        !matches!(e.surface(), Some(Surface::CommitLog { .. })),
        "no dive from stale data"
    );
    // the card is the fallback: it blames the cursor's own line
    pump_ready(&mut e, |e| e.seam_blame_card().is_some_and(|c| c.line == 2));
}

/// The return point restores even when the origin buffer is not
/// the one the close would land on next (0011 §1).
#[test]
fn return_point_restores_when_origin_not_current() {
    crate::real_git();
    let (dir, mut e) = fixture();
    let root = dir.path();
    settle(&mut e, |e| e.git().is_some());
    e.feed_text("j$"); // line 2, end
    let want = e.head();
    e.seam_open_log(false);
    pump(&mut e);
    std::fs::write(root.join("g.rs"), "other\n").unwrap();
    let origin = e.first_doc();
    e.open_fixture(&root.join("g.rs")).unwrap();
    assert_ne!(e.current(), origin, "switched away from the log's origin");
    // back onto the log surface
    assert!(e.seam_focus_surface_named("log"), "log surface in mru");
    e.set_head(0);
    e.feed_text("q");
    assert_eq!(e.current(), origin, "closing switches back to the origin");
    assert_eq!(e.head(), want, "cursor restored, not line 1");
    assert_eq!(e.buf().line_of(e.head()), 1);
}

/// A log result for a dead surface cannot land in the buffer that
/// recycled its index (0011 §2) — the request registry is the gate.
#[test]
fn stale_log_results_are_dropped() {
    crate::real_git();
    let (_d, mut e) = fixture();
    e.seam_open_log(false);
    let dead_surface = e.current(); // the log surface's id
    let stale_ticket = e.seam_log_ticket(dead_surface).expect("request registered");
    e.feed_text("q"); // closes the surface
    e.seam_handle_git_job(GitJob::Log(strop_core::worker::Completion {
        ticket: stale_ticket,
        outcome: strop_core::worker::Outcome::Success(strop_engine::editor::git_memory::LogDone {
            rows: vec![LogRow {
                graph: "POISON ROW".into(),
                commit: None,
            }],
            cut_short: false,
        }),
    }));
    for (i, text) in e.seam_document_texts().into_iter().enumerate() {
        assert!(!text.contains("POISON"), "document {i} clobbered: {text}");
    }
    // the live path still delivers
    e.seam_open_log(false);
    pump(&mut e);
    assert!(e.buf().text().to_string().contains("add b"));
}

/// A late gutter result for a toggled-off buffer is dropped: the
/// entry is the toggle, not the job (0011 §2).
#[test]
fn gutter_result_dropped_after_toggle_off() {
    crate::real_git();
    let (_dir, mut e) = fixture();
    let key = e.current();
    settle(&mut e, |e| e.git().is_some());
    e.feed_text(" gB"); // on (job in flight)
    let ticket = e
        .seam_blame_gutter_request(key)
        .expect("gutter owns its request");
    e.feed_text(" gB"); // off: entry removed, request cancelled
    assert_eq!(e.seam_blame_gutter_count(), 0);
    e.seam_handle_git_job(GitJob::Gutter(strop_core::worker::Completion {
        ticket,
        outcome: strop_core::worker::Outcome::Success(vec![strop_git::memory::BlameLine {
            sha: "deadbeef".into(),
            author: "nobody".into(),
            age: "1m".into(),
            ts: 0,
        }]),
    }));
    assert_eq!(
        e.seam_blame_gutter_count(),
        0,
        "a late job must not re-open a closed gutter"
    );
}

/// Enter on a file of a commit dives to its delta, which knows the
/// commit and file it shows.
#[test]
fn a_commit_file_dives_to_its_delta() {
    crate::real_git();
    let (_d, mut e) = multi_file_fixture();
    e.seam_open_log(false);
    pump(&mut e);
    e.feed(Key::Enter); // newest commit → changed files
    settle(&mut e, |e| {
        matches!(e.surface(), Some(Surface::ChangedFiles { .. }))
    });
    e.feed(Key::Enter); // the view opens on a.rs → its delta
    settle(&mut e, |e| {
        matches!(
            e.surface(),
            Some(Surface::Diff {
                commit: Some(_),
                ..
            })
        )
    });
    match e.surface() {
        Some(Surface::Diff {
            hunks,
            commit: Some(commit),
            ..
        }) => {
            assert_eq!(hunks.label(), "a.rs");
            assert_eq!(commit.current, std::path::Path::new("a.rs"));
        }
        other => panic!("not a commit diff: {other:?}"),
    }
}

/// `q` in a split closes the pane (buffer stays); the last pane's
/// `q` closes the buffer and restores the origin (0011 §1).
#[test]
fn q_in_split_closes_pane_then_buffer() {
    crate::real_git();
    let (_d, mut e) = fixture();
    e.seam_open_log(false);
    pump(&mut e);
    e.feed_text(":vs<cr>"); // split: both panes show the log
    assert_eq!(e.seam_pane_count(), 2);
    e.feed_text("q");
    assert_eq!(e.seam_pane_count(), 1, "q closes the pane in a split");
    assert_eq!(e.seam_doc_count(), 2, "the surface buffer survives");
    assert!(
        matches!(e.surface(), Some(Surface::CommitLog { .. })),
        "still on the log"
    );
    e.feed_text("q");
    assert_eq!(e.seam_doc_count(), 1, "the last pane's q closes the buffer");
    assert_eq!(e.current(), e.first_doc(), "back on the origin buffer");
    assert!(e.surface().is_none());
}

#[test]
fn hunk_discard_undoes_byte_exact() {
    crate::real_git();
    // 0020 §7: discard creates a committed undo step; u restores the
    // exact pre-discard worktree text
    let (_d, mut e) = fixture();
    settle(&mut e, |e| e.git().is_some());
    // the edit happens IN the editor (live buffer = the worktree state)
    e.feed_text("Gofn c() {}");
    e.feed(strop_core::frontend_input::Key::Esc);
    let before = e.buf().text().to_string();
    e.seam_refresh_hunks();
    // the gutter is async: pump the job like the event loop
    settle(&mut e, |e| !e.seam_hunk_loading());
    assert!(!e.hunks().is_empty(), "the worktree edit shows as a hunk");
    e.seam_discard_hunk();
    assert_eq!(e.buf().text().to_string(), "fn a() {}\nfn b() {}\n");
    // u restores the exact pre-discard text
    e.feed_text("u");
    assert_eq!(e.buf().text().to_string(), before);
    // and redo discards again
    e.feed(strop_core::frontend_input::Key::CtrlR);
    assert_eq!(e.buf().text().to_string(), "fn a() {}\nfn b() {}\n");
}

#[test]
fn git_log_on_a_dirty_buffer_opens_the_log() {
    crate::real_git();
    let (_dir, mut e) = strop_engine::editor::test_support::git::fixture();
    e.feed_text("x");
    assert!(e.buf().is_dirty());
    e.feed_text(" gl");
    assert!(matches!(e.surface(), Some(Surface::CommitLog { .. })));
}

#[test]
fn a_commits_diff_has_no_path() {
    crate::real_git();
    use strop_engine::editor::test_support::git::{fixture, pump, settle};
    use strop_engine::editor::Surface;
    let (_directory, mut e) = fixture();
    e.seam_open_log(false);
    pump(&mut e);
    e.feed(Key::Enter);
    settle(&mut e, |e| {
        matches!(e.surface(), Some(Surface::ChangedFiles { .. }))
    });
    e.feed(Key::Enter);
    settle(&mut e, |e| {
        matches!(e.surface(), Some(Surface::Diff { .. }))
    });
    e.feed(Key::Esc);
    e.wait_symbols();
    assert!(e.buf().text().to_string().contains("fn b() {}"));
    assert_eq!(e.seam_scope_path(), None, "a diff of a Rust file");
}

/// The real job: every page lands, and the log reads as git printed it.
#[test]
fn the_real_log_fills_the_surface() {
    crate::real_git();
    let (_d, mut e) = fixture();
    e.seam_open_log(false);
    pump(&mut e);
    let text = e.buf().text().to_string();
    assert!(text.contains("add b") && text.contains("first"), "{text}");
    assert_eq!(
        e.seam_log_rows().expect("a log surface"),
        text.lines().count()
    );
}

/// #989: the session stays pending until the log's rows are in, not only
/// until the first page is. A history longer than one page is read to
/// its last row before `async_pending` may go quiet.
#[test]
fn the_session_is_pending_until_every_row_of_a_multi_page_log_is_in() {
    crate::real_git();
    let (dir, mut e) = fixture();
    let extra = 120;
    for n in 0..extra {
        let status = std::process::Command::new("git")
            .current_dir(dir.path())
            .args(["commit", "-q", "--allow-empty", "-m", &format!("more {n}")])
            .status()
            .unwrap();
        assert!(status.success());
    }
    e.seam_open_log(false);
    strop_engine::editor::test_support::git::settle(&mut e, |e| !e.async_pending());
    assert_eq!(
        e.seam_log_rows().expect("a log surface"),
        extra + 2,
        "pending went quiet early"
    );
}
