//! Headless driver (0006 tier 2 prototype): scripted keys in, cell-grid
//! frames + state JSON out. Deterministic — no PTY, no timing.
//!
//! R11: every external input and delivery enters through the tape's
//! recording wrapper (`recorded_action`), so a `--log-content` capture of
//! a headless run is a complete forensic recording and `strop replay`
//! reproduces it without the script, the clock or the host.

pub(crate) mod directives;
mod driver;
pub(crate) use driver::run_script;

#[cfg(test)]
mod diff_surface_tests {
    use strop_git::{DiffLine, Hunk, LineOrigin};

    fn hunk() -> Hunk {
        Hunk::build(
            1,
            2,
            1,
            3,
            vec![
                DiffLine {
                    has_newline: true,
                    origin: LineOrigin::Context,
                    old_lineno: Some(1),
                    new_lineno: Some(1),
                    text: "fn a() {}".into(),
                },
                DiffLine {
                    has_newline: true,
                    origin: LineOrigin::Deletion,
                    old_lineno: Some(2),
                    new_lineno: None,
                    text: "fn old() {}".into(),
                },
                DiffLine {
                    has_newline: true,
                    origin: LineOrigin::Addition,
                    old_lineno: None,
                    new_lineno: Some(2),
                    text: "fn new() {}".into(),
                },
                DiffLine {
                    has_newline: true,
                    origin: LineOrigin::Addition,
                    old_lineno: None,
                    new_lineno: Some(3),
                    text: "fn extra() {}".into(),
                },
            ],
        )
    }

    /// Golden shape of a diff surface frame (0010 §4): heading row, hunk
    /// header, both sides' numbers, no raw-patch noise, no prefixes.
    #[test]
    fn diff_surface_frame_shape() {
        let mut e =
            crate::editor::Editor::new_in(strop_core::Buffer::from_text("x\n"), "/recorded".into());
        e.fixture_git_context();
        e.open_delta(
            "delta",
            crate::editor::PreparedDiff::new("f.rs".into(), vec![hunk()]),
            None,
            None,
        );
        let frame = crate::frame_string(&mut e, 80, 20).unwrap();
        // the file's heading: the rule, the name, `+N -M` at the edge
        let heading = frame
            .lines()
            .find(|row| row.contains(" f.rs ─"))
            .unwrap_or_default();
        assert!(heading.starts_with("──"), "heading: {frame}");
        assert!(heading.trim_end().ends_with("─ +2 -1"), "heading: {frame}");
        assert!(
            frame.contains("   ⋮   ⋮  @@ -1,2 +1,3 @@"),
            "hunk header: {frame}"
        );
        // both numbers on context, one side blank on add/del rows
        assert!(
            frame.contains("  1   1  fn a() {}"),
            "context gutter: {frame}"
        );
        assert!(
            frame.contains("▎      2  fn new() {}"),
            "addition gutter: {frame}"
        );
        assert!(
            frame.contains("▎  2      fn old() {}"),
            "deletion gutter: {frame}"
        );
        assert!(
            !frame.contains("+fn new"),
            "no + prefix in content: {frame}"
        );
        assert!(
            !frame.contains("diff --git"),
            "no raw patch header: {frame}"
        );
    }

    /// `q` hands the cursor back to the buffer the surface opened from.
    #[test]
    fn surface_close_restores_cursor() {
        let mut e = crate::editor::Editor::new_in(
            strop_core::Buffer::from_text("a\nb\nc\n"),
            "/recorded".into(),
        );
        e.fixture_git_context();
        e.feed_text("jj"); // line 3
        e.open_delta(
            "hunk",
            crate::editor::PreparedDiff::new("hunk".into(), vec![hunk()]),
            None,
            None,
        );
        assert_eq!(
            e.buf().line_of(e.head()),
            0,
            "surface starts at its own top"
        );
        e.feed_text("q");
        assert_eq!(e.current(), e.first_doc());
        assert_eq!(e.buf().line_of(e.head()), 2, "cursor returned to line 3");
    }
}

#[cfg(test)]
mod script_tests {
    #[test]
    fn quit_with_unconsumed_frame_and_state_is_an_error() {
        let e =
            crate::editor::Editor::new_in(strop_core::Buffer::from_text("x\n"), "/recorded".into());
        let mut out = Vec::new();
        let error =
            crate::headless::run_script(e, "keys :q!<cr>\nframe\nstate\n", 60, 10, &mut out, None)
                .unwrap_err();
        assert!(error
            .to_string()
            .contains("editor quit with unconsumed directive"));
    }

    #[test]
    fn post_quit_settle_still_drains_cleanup() {
        let e =
            crate::editor::Editor::new_in(strop_core::Buffer::from_text("x\n"), "/recorded".into());
        let mut out = Vec::new();
        crate::headless::run_script(e, "keys :q!<cr>\nsettle\n", 60, 10, &mut out, None).unwrap();
    }

    #[test]
    fn buffer_preserves_worker_roots_but_not_command_home() {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path().canonicalize().unwrap();
        let files = cwd.join("data/Trash/files");
        std::fs::create_dir_all(&files).unwrap();
        let mut editor =
            crate::editor::Editor::new_in(strop_core::Buffer::from_text(""), cwd.clone());
        editor.set_host_env(strop_engine::effect::HostEnv {
            home: Some(cwd.join("home")),
            data_home: Some(cwd.join("data")),
            ..Default::default()
        });
        let mut editor = super::driver::replace_buffer(editor, "replacement\n").unwrap();
        editor.feed_text(":cd ~<cr>");
        assert_eq!(editor.message(), "no home directory");
        editor.feed_text(":w data/Trash/files/note.txt<cr>");
        editor.wait_io().unwrap();
        assert!(
            editor.message().contains("native Trash storage"),
            "{}",
            editor.message()
        );
        assert!(!files.join("note.txt").exists());

        let ssh = cwd.join("home/.ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        std::fs::write(ssh.join("config"), "Host injected-destination\n").unwrap();
        editor.feed_text(":remote<cr>");
        editor.wait_io().unwrap();
        let choices = &editor.picker().unwrap().picker.items;
        assert!(choices
            .iter()
            .any(|item| item.text.contains("injected-destination")));
    }

    #[test]
    fn buffer_directive_preserves_terminal_composition_settings() {
        let mut e =
            crate::editor::Editor::new_in(strop_core::Buffer::from_text("x\n"), "/recorded".into());
        e.set_terminal_capture(true);
        e.set_terminal_keyboard(strop_terminal::model::SUPPORTED_KEYBOARD_FLAGS)
            .unwrap();
        let e = super::driver::replace_buffer(e, "replacement\n").unwrap();
        assert!(e.terminal_capture_enabled());
        assert_eq!(
            e.terminal_keyboard_flags(),
            strop_terminal::model::SUPPORTED_KEYBOARD_FLAGS
        );
    }
}
