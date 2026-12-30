use super::*;
use strop_core::frontend_input::Key;

#[test]
fn status_lists_sections_and_lands_on_the_first_file() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    assert_eq!(e.buf().name.as_deref(), Some("git status"));
    assert_eq!(
        text(&e),
        "Head: main\n\
         \n\
         Unstaged\n\
         M notes.md\n\
         M src/lib.rs\n\
         \n\
         Untracked\n\
         ? scratch.txt\n"
    );
    assert_eq!(cursor_line(&e), "M notes.md");
    // a section's count is its heading's fact, drawn and not in the text
    let view = e.status_view().unwrap();
    assert_eq!(view.count(strop_git::Section::Unstaged), 2);
    assert_eq!(view.count(strop_git::Section::Untracked), 1);
    assert!(e.buf().readonly);
    // a second press returns to the same buffer instead of stacking one
    let status = e.current();
    e.feed_text(":e src/lib.rs\r");
    settle_work(&mut e);
    key(&mut e, " gg");
    assert_eq!(e.current(), status);
    drop(dir);
}

#[test]
fn a_clean_tree_says_so() {
    crate::real_git();
    let (_dir, mut e) = work_fixture();
    key(&mut e, " gg");
    assert_eq!(
        text(&e),
        "Head: main\n\nNothing to commit, working tree clean\n"
    );
    e.feed_text("s");
    assert_eq!(e.message(), "no file or hunk here");
}

#[test]
fn s_stages_u_unstages_and_dash_toggles_the_file_under_the_cursor() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    key(&mut e, "s");
    assert_eq!(e.message(), "staged notes.md");
    assert_eq!(
        porcelain(dir.path()),
        "M  notes.md\n M src/lib.rs\n?? scratch.txt\n"
    );
    // the cursor stays in the unstaged list, on the file that took its place
    assert_eq!(cursor_line(&e), "M src/lib.rs");
    assert!(text(&e).contains("Staged\nM notes.md\n\nUnstaged\n"));

    goto(&mut e, "M notes.md");
    key(&mut e, "s");
    assert_eq!(e.message(), "already staged");
    key(&mut e, "u");
    assert_eq!(e.message(), "unstaged notes.md");
    assert!(porcelain(dir.path()).starts_with(" M notes.md\n"));

    goto(&mut e, "? scratch.txt");
    key(&mut e, "-");
    assert!(porcelain(dir.path()).contains("A  scratch.txt\n"));
    goto(&mut e, "A scratch.txt");
    key(&mut e, "-");
    assert!(porcelain(dir.path()).contains("?? scratch.txt\n"));
}

#[test]
fn a_stage_says_so_when_the_view_moved_while_it_ran() {
    crate::real_git();
    // the index write refreshes the status buffer (a watcher hint, the
    // previous mutation landing) before this completion arrives: the
    // stage landed and the echo row still reports it
    let (dir, mut e) = status_fixture();
    e.feed_text("s");
    e.seam_invalidate_git_view();
    e.seam_refresh_status_buffers();
    settle_work(&mut e);
    assert_eq!(e.message(), "staged notes.md");
    assert!(porcelain(dir.path()).starts_with("M  notes.md\n"));
}

#[test]
fn a_section_heading_acts_on_every_file_in_it() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    goto(&mut e, "Unstaged");
    key(&mut e, "s");
    assert_eq!(e.message(), "staged 2 files");
    assert_eq!(
        porcelain(dir.path()),
        "M  notes.md\nM  src/lib.rs\n?? scratch.txt\n"
    );
    goto(&mut e, "Staged");
    key(&mut e, "u");
    assert_eq!(e.message(), "unstaged 2 files");
    assert_eq!(
        porcelain(dir.path()),
        " M notes.md\n M src/lib.rs\n?? scratch.txt\n"
    );
}

#[test]
fn equals_shows_the_diff_inline_and_s_stages_one_hunk() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    goto(&mut e, "M src/lib.rs");
    key(&mut e, "=");
    let shown = text(&e);
    assert!(
        shown.contains("M src/lib.rs\n@@ -1,5 +1,5 @@\n line 1\n-line 2\n+line two\n line 3\n"),
        "{shown}"
    );
    assert!(shown.contains("-line 19\n+line nineteen\n"), "{shown}");
    assert_eq!(
        cursor_line(&e),
        "M src/lib.rs",
        "the cursor stays on the file"
    );

    // ]c walks hunk headers; s on a hunk stages only that hunk
    key(&mut e, "]c");
    assert_eq!(cursor_line(&e), "@@ -1,5 +1,5 @@");
    key(&mut e, "]c");
    assert!(cursor_line(&e).starts_with("@@ -16,5 +16,5 @@"));
    key(&mut e, "]c");
    assert_eq!(e.message(), "no more hunks");
    key(&mut e, "[c");
    assert_eq!(cursor_line(&e), "@@ -1,5 +1,5 @@");
    key(&mut e, "j"); // a line inside the hunk works like its header
    key(&mut e, "s");
    assert_eq!(e.message(), "hunk staged");
    assert!(porcelain(dir.path()).contains("MM src/lib.rs\n"));
    let staged = git_out(dir.path(), &["diff", "--cached", "--", "src/lib.rs"]);
    assert!(staged.contains("+line two") && !staged.contains("nineteen"));
    // the unstaged copy still shows the other hunk, and the cursor is on it
    assert!(cursor_line(&e).starts_with("@@ -16,5 +16,5 @@"));

    // = again, from any row of the diff, hides it
    key(&mut e, "=");
    assert_eq!(cursor_line(&e), "M src/lib.rs");
    assert!(!text(&e).contains("@@"));
}

#[test]
fn u_on_a_staged_hunk_unstages_only_that_hunk() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    git(dir.path(), &["add", "src/lib.rs"]);
    key(&mut e, " gg");
    goto(&mut e, "M src/lib.rs");
    key(&mut e, "=");
    key(&mut e, "]c");
    key(&mut e, "u");
    assert_eq!(e.message(), "hunk unstaged");
    let staged = git_out(dir.path(), &["diff", "--cached", "--", "src/lib.rs"]);
    assert!(!staged.contains("+line two") && staged.contains("+line nineteen"));
}

#[test]
fn status_native_name_hunk_keys_target_the_original_path() {
    crate::real_git();
    let (dir, mut e) = work_fixture();
    let root = dir.path();
    for name in ["a\nb", r"a\nb"] {
        std::fs::write(root.join(name), "old\n").unwrap();
    }
    git(root, &["add", "--", "a\nb", r"a\nb"]);
    git(root, &["commit", "-qm", "two distinct names"]);
    std::fs::write(root.join("a\nb"), "newline edit\n").unwrap();
    std::fs::write(root.join(r"a\nb"), "backslash edit\n").unwrap();

    key(&mut e, " gg");
    goto(&mut e, r"M a\nb");
    key(&mut e, "=");
    goto(&mut e, "+newline edit");
    key(&mut e, "s");
    let repo = strop_host::git::Repo::discover(root, &strop_host::cap::mint_host_caps()).unwrap();
    assert_eq!(
        repo.index_bytes(Path::new("a\nb")).unwrap(),
        b"newline edit\n"
    );
    assert_eq!(repo.index_bytes(Path::new(r"a\nb")).unwrap(), b"old\n");

    goto(&mut e, r"M a\nb");
    key(&mut e, "=");
    goto(&mut e, "+newline edit");
    key(&mut e, "u");
    assert_eq!(repo.index_bytes(Path::new("a\nb")).unwrap(), b"old\n");
    assert_eq!(repo.index_bytes(Path::new(r"a\nb")).unwrap(), b"old\n");
}

#[test]
fn x_discards_only_after_y_confirms() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    key(&mut e, "X");
    assert_eq!(
        e.message(),
        "discard changes to notes.md? y confirms, any other key cancels"
    );
    key(&mut e, "j");
    assert_eq!(e.message(), "discard cancelled");
    assert_eq!(
        cursor_line(&e),
        "M notes.md",
        "the cancelling key is consumed"
    );
    assert!(porcelain(dir.path()).contains(" M notes.md"));

    key(&mut e, "X");
    key(&mut e, "y");
    assert_eq!(e.message(), "discarded notes.md");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("notes.md")).unwrap(),
        "# notes\n"
    );

    goto(&mut e, "? scratch.txt");
    key(&mut e, "X");
    assert!(e.message().starts_with("delete untracked scratch.txt?"));
    key(&mut e, "y");
    assert!(!dir.path().join("scratch.txt").exists());
    assert_eq!(porcelain(dir.path()), " M src/lib.rs\n");
}

#[test]
fn x_on_a_hunk_reverts_that_hunk_and_staged_rows_refuse() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    goto(&mut e, "M src/lib.rs");
    key(&mut e, "=");
    key(&mut e, "]c");
    key(&mut e, "X");
    assert!(e.message().starts_with("discard this hunk of src/lib.rs?"));
    key(&mut e, "y");
    let file = std::fs::read_to_string(dir.path().join("src/lib.rs")).unwrap();
    assert!(file.contains("line 2\n") && file.contains("line nineteen\n"));

    goto(&mut e, "M notes.md");
    key(&mut e, "s");
    goto(&mut e, "M notes.md");
    key(&mut e, "X");
    assert_eq!(
        e.message(),
        "discard works on unstaged changes — u unstages first"
    );
    key(&mut e, "y");
    assert!(porcelain(dir.path()).contains("M  notes.md"));
}

/// A buffer open on a discarded file shows the restored text.
#[test]
fn discarding_reloads_the_open_buffer() {
    crate::real_git();
    let (dir, mut e) = work_fixture();
    let file = e.current();
    dirty(dir.path());
    e.feed_text(":e\r");
    settle_work(&mut e);
    assert_eq!(e.buf().line_text(1), "line two");
    key(&mut e, " gg");
    goto(&mut e, "M src/lib.rs");
    key(&mut e, "X");
    key(&mut e, "y");
    assert_eq!(e.doc(file).buf().line_text(1), "line 2");
}

#[test]
fn enter_opens_the_file_and_a_diff_row_opens_at_its_line() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    goto(&mut e, "M src/lib.rs");
    key(&mut e, "=");
    goto(&mut e, "+line nineteen");
    e.feed(Key::Enter);
    settle_work(&mut e);
    assert_eq!(
        e.buf().path.as_deref(),
        Some(dir.path().join("src/lib.rs").as_path())
    );
    assert_eq!(e.buf().line_of(e.head()), 18, "the hunk row's own line");

    key(&mut e, " gg");
    goto(&mut e, "Unstaged");
    e.feed(Key::Enter);
    assert_eq!(e.message(), "no file here");
}

#[test]
fn status_native_names_open_from_their_display_rows() {
    crate::real_git();
    let (dir, mut e) = work_fixture();
    // The literal backslash spelling and the newline must remain distinct.
    let files = [
        ("a\nb", r"? a\nb"),
        (r"a\nb", r"? a\\nb"),
        ("c\td", r"? c\td"),
        ("ordinary", "? ordinary"),
    ];
    for (name, _) in files {
        std::fs::write(dir.path().join(name), "contents\n").unwrap();
    }
    for (name, label) in files {
        key(&mut e, " gg");
        goto(&mut e, label);
        assert_eq!(cursor_line(&e), label);
        e.feed(Key::Enter);
        settle_work(&mut e);
        assert_eq!(
            e.buf().path.as_deref(),
            Some(dir.path().join(name).as_path())
        );
        assert_eq!(text(&e), "contents\n");
    }
}

#[test]
fn the_buffer_follows_the_tree_and_keeps_the_cursor() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    goto(&mut e, "M src/lib.rs");
    // git ran somewhere else; the watcher (or focus) asks for a refresh
    git(dir.path(), &["add", "notes.md"]);
    std::fs::write(dir.path().join("another.txt"), "x\n").unwrap();
    e.seam_refresh_status_buffers();
    settle_work(&mut e);
    assert_eq!(cursor_line(&e), "M src/lib.rs");
    assert!(text(&e).contains("Staged\nM notes.md\n"));
    assert!(text(&e).contains("Untracked\n? another.txt\n? scratch.txt\n"));
}

#[test]
fn motions_search_and_yank_work_like_any_buffer() {
    crate::real_git();
    let (_dir, mut e) = status_fixture();
    key(&mut e, "gg/scratch\r");
    assert_eq!(cursor_line(&e), "? scratch.txt");
    key(&mut e, "yy");
    assert_eq!(e.register(None).text, "? scratch.txt\n");
    key(&mut e, "q");
    assert_ne!(e.buf().name.as_deref(), Some("git status"));
}

/// 0100 §9: a section's yank is its name (the count is drawn, not text),
/// and a yanked hunk is still a patch `git apply` takes.
#[test]
fn a_yank_is_words_and_a_hunk_is_a_patch() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    goto(&mut e, "Unstaged");
    key(&mut e, "yy");
    assert_eq!(e.register(None).text, "Unstaged\n");
    goto(&mut e, "M src/lib.rs");
    key(&mut e, "=");
    goto(&mut e, "@@ -1,5");
    key(&mut e, "y6j");
    let hunk = e.register(None).text;
    assert!(hunk.starts_with("@@ -1,5 +1,5 @@\n line 1\n-line 2\n+line two\n"));
    let patch = dir.path().join("hunk.patch");
    std::fs::write(
        &patch,
        format!("--- a/src/lib.rs\n+++ b/src/lib.rs\n{hunk}"),
    )
    .unwrap();
    let check = std::process::Command::new("git")
        .args(["apply", "--check", "--reverse"])
        .arg(&patch)
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
}

#[test]
fn a_remote_repository_refuses_in_one_sentence() {
    crate::real_git();
    let (_dir, mut e) = work_fixture();
    e.seam_set_git_context(strop_git::GitContext {
        repo: strop_git::RepoTarget::Remote {
            endpoint: strop_core::workspace::RemoteEndpoint::parse("ssh://fixture").unwrap(),
            workdir: "/repo".into(),
        },
        head_sha: None,
        head_branch: None,
    });
    let before = e.current();
    for (keys, what) in [(" gg", "status"), (" gc", "commit"), (" gb", "branches")] {
        e.feed_text(keys);
        assert_eq!(e.message(), format!("git {what} needs a local repository"));
        assert_eq!(e.current(), before);
        assert!(e.picker().is_none());
    }
}

/// The editor keeps a lock file beside every open file. Those are its
/// own: never listed, never staged by a section heading, never counted
/// in the commit summary.
#[test]
fn the_editor_s_own_lock_files_are_not_changes() {
    crate::real_git();
    let (dir, mut e) = work_fixture();
    dirty(dir.path());
    let lock = format!(".strop-lock-{}", "a".repeat(64));
    std::fs::write(dir.path().join(&lock), "").unwrap();
    std::fs::write(dir.path().join("src").join(&lock), "").unwrap();
    key(&mut e, " gg");
    assert!(!text(&e).contains(".strop-lock"), "{}", text(&e));
    assert!(text(&e).contains("Untracked\n? scratch.txt\n"));
    goto(&mut e, "Untracked");
    key(&mut e, "s");
    assert_eq!(e.message(), "staged scratch.txt");
    key(&mut e, "cc");
    assert!(text(&e).contains("# Not in this commit: 2 unstaged, 0 untracked.\n"));
}

/// 0003 §5.7: every key this release adds renders in `?`.
#[test]
fn every_new_key_renders_in_help() {
    crate::real_git();
    let (_dir, mut e) = work_fixture();
    e.feed_text(" ?");
    let help = Editor::seam_unwrapped_help(&text(&e));
    for row in [
        "status: changed files",
        "commit (:wq commits, :q! aborts)",
        "branches: switch / create",
        "blame gutter / card",
        "hunk: stage",
        "hunk: unstage",
        "hunk: discard",
        "status: stage / unstage / toggle the file, hunk or section",
        "status: stage all (Visual s stages selected files)",
        "status: show / hide the file's diff",
        "status: discard (y confirms)",
        "status: commit / amend",
        "status: open the file at the cursor",
        "status: next / prev hunk",
    ] {
        assert!(help.contains(row), "help is missing {row:?}:\n{help}");
    }
}

/// Saving a file in the editor is a change to the tree: an open status
/// buffer shows it without being asked.
#[test]
fn saving_a_file_updates_the_status_buffer() {
    crate::real_git();
    let (_dir, mut e) = work_fixture();
    let file = e.current();
    key(&mut e, " gg");
    let status = e.current();
    assert!(text(&e).contains("working tree clean"));
    e.switch_to(file);
    e.feed_text("Onew first line");
    e.feed(Key::Esc);
    key(&mut e, ":w\r");
    // (the saved file now has a lock beside it: that is not a change)
    assert!(!e.doc(status).buf().text().to_string().contains("Untracked"));
    assert!(
        e.doc(status)
            .buf()
            .text()
            .to_string()
            .contains("Unstaged\nM src/lib.rs\n"),
        "{}",
        e.doc(status).buf().text()
    );
}

/// `s` on the diff of an untracked file adds the file itself.
#[test]
fn staging_an_untracked_file_from_its_diff_adds_the_file() {
    crate::real_git();
    let (dir, mut e) = status_fixture();
    goto(&mut e, "? scratch.txt");
    key(&mut e, "=");
    goto(&mut e, "+todo");
    key(&mut e, "s");
    assert_eq!(e.message(), "staged scratch.txt");
    assert!(porcelain(dir.path()).contains("A  scratch.txt\n"));
}

/// Every file row's `+N -M` is in the snapshot (0100 §7), the same
/// lines its expanded diff shows; a binary file says so instead.
#[test]
fn the_snapshot_counts_each_files_lines() {
    crate::real_git();
    let (dir, mut e) = work_fixture();
    dirty(dir.path());
    std::fs::write(dir.path().join("logo.bin"), b"\0\x01\x02").unwrap();
    git(dir.path(), &["add", "logo.bin"]);
    key(&mut e, " gg");
    let view = e.status_view().expect("a status buffer");
    let stat = |rel: &str| {
        let index = view
            .tree
            .entries
            .iter()
            .position(|entry| entry.rel == Path::new(rel))
            .unwrap_or_else(|| panic!("no entry {rel}"));
        view.stat(index)
            .unwrap_or_else(|| panic!("no count for {rel}"))
    };
    let lines = |added, deleted| strop_git::LineStat {
        added,
        deleted,
        binary: false,
    };
    assert_eq!(stat("src/lib.rs"), lines(2, 2), "two lines changed");
    assert_eq!(stat("notes.md"), lines(1, 0));
    assert_eq!(stat("scratch.txt"), lines(1, 0), "untracked: all added");
    assert!(stat("logo.bin").binary);
    // the buffer text is what it was
    assert!(text(&e).contains("A logo.bin\n"), "{}", text(&e));
}
