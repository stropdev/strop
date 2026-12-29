//! Ephemeral presentation. Unlike a retained record, this owns no recovery
//! action and is visible only while the editor still says the same thing.
use crate::view::{EchoKind, EchoView, KeyHint};
use strop_core::frontend_input::Key;

mod disk;
mod unsaved;

/// Idle Normal-mode newcomer hints (#451): the keys stay unbound.
const NEWCOMER_EXITS: &[(Key, &str, &str, &str)] = &[
    (Key::CtrlC, "Ctrl-C does not quit", ":q", "quits"),
    (Key::CtrlQ, "Ctrl-Q does not quit", ":q", "quits"),
    (Key::CtrlS, "Ctrl-S does not save", ":w", "saves"),
];

#[derive(Debug, Clone)]
pub(crate) struct Notice {
    pub kind: EchoKind,
    pub text: String,
    pub hints: Vec<KeyHint>,
    pub right: Option<String>,
    pub second: Option<String>,
}

impl Notice {
    pub(crate) fn view(&self) -> EchoView<'_> {
        EchoView {
            kind: self.kind,
            text: &self.text,
            hints: &self.hints,
            right: self.right.as_deref(),
            second: self.second.as_deref(),
        }
    }

    pub(crate) fn folder_pending(
        counts: crate::editor::filesystem::draft::PendingChanges,
    ) -> Option<Self> {
        let total = counts.total();
        if total == 0 {
            return None;
        }
        let mut parts = Vec::new();
        if counts.new > 0 {
            parts.push(format!("{} new", counts.new));
        }
        if counts.rename > 0 {
            parts.push(if counts.rename == 1 {
                "1 rename".to_string()
            } else {
                format!("{} renames", counts.rename)
            });
        }
        if counts.copy > 0 {
            parts.push(if counts.copy == 1 {
                "1 copy".to_string()
            } else {
                format!("{} copies", counts.copy)
            });
        }
        if counts.remove > 0 {
            parts.push(if counts.trash {
                format!("{} trash", counts.remove)
            } else if counts.remove == 1 {
                "1 delete".to_string()
            } else {
                format!("{} deletes", counts.remove)
            });
        }
        let lead = if total == 1 {
            "1 change waiting".to_string()
        } else {
            format!("{total} changes waiting")
        };
        Some(Self {
            kind: EchoKind::Message,
            text: format!("{lead}: {}", parts.join(", ")),
            hints: vec![
                KeyHint {
                    keys: ":w",
                    label: "review them".into(),
                    short: Some((":w", "review")),
                    rank: 0,
                },
                KeyHint {
                    keys: ":e!",
                    label: "drop them".into(),
                    short: Some((":e!", "drop")),
                    rank: 1,
                },
            ],
            right: None,
            second: None,
        })
    }

    pub(in crate::editor) fn newcomer_exit(key: Key) -> Option<Self> {
        let &(_, text, keys, label) = NEWCOMER_EXITS
            .iter()
            .find(|(bound, _, _, _)| *bound == key)?;
        Some(Self {
            kind: EchoKind::Info,
            text: text.into(),
            hints: vec![KeyHint {
                keys,
                label: label.into(),
                short: None,
                rank: 0,
            }],
            right: None,
            second: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{paint_view::echo_view, Editor};
    use strop_core::Buffer;

    #[test]
    fn a_later_message_or_key_cannot_inherit_the_previous_notice() {
        let mut editor = Editor::new(Buffer::from_text("line\n"));
        let text = "hit 3 of 30";
        let notice = || Notice {
            kind: EchoKind::Message,
            text: text.into(),
            hints: vec![KeyHint {
                keys: "]q",
                label: "next".into(),
                short: None,
                rank: 0,
            }],
            right: Some("3/30".into()),
            second: Some("result in another file".into()),
        };
        editor.say(notice());
        assert_eq!(editor.message(), text);
        assert_eq!(echo_view(&editor), Some(notice().view()));
        editor.message = "written".into();
        let view = echo_view(&editor).unwrap();
        assert_eq!(view.text, "written");
        assert!(view.hints.is_empty() && view.right.is_none() && view.second.is_none());
        editor.say(notice());
        editor.feed_text("l");
        editor.message = text.into();
        assert!(echo_view(&editor).unwrap().hints.is_empty());
        editor.fail(text.into());
        assert!(editor.message_failed());
        editor.say(notice());
        assert!(!editor.message_failed());
    }

    #[test]
    fn idle_normal_newcomer_exit_keys_emit_info_notices_with_hints() {
        let mut editor = Editor::new(Buffer::from_text("hello\n"));
        for (key, text, hint_key, hint_label) in [
            (Key::CtrlC, "Ctrl-C does not quit", ":q", "quits"),
            (Key::CtrlQ, "Ctrl-Q does not quit", ":q", "quits"),
            (Key::CtrlS, "Ctrl-S does not save", ":w", "saves"),
        ] {
            editor.feed(key);
            assert!(!editor.should_quit, "{key:?} must not quit");
            assert!(!editor.message_failed(), "{key:?} is info, not failure");
            let view = echo_view(&editor).expect("notice visible");
            assert_eq!(view.kind, EchoKind::Info, "{key:?}");
            assert_eq!(view.text, text, "{key:?}");
            assert_eq!(
                view.hints,
                &[KeyHint {
                    keys: hint_key,
                    label: hint_label.into(),
                    short: None,
                    rank: 0,
                }],
                "{key:?}"
            );
        }
        // Read-only buffers keep the same idle Normal hints.
        editor.set_readonly(strop_core::ReadonlyReason::Command);
        editor.feed(Key::CtrlC);
        let view = echo_view(&editor).expect("readonly ctrl-c notice");
        assert_eq!(view.kind, EchoKind::Info);
        assert_eq!(view.text, "Ctrl-C does not quit");
    }

    #[test]
    fn pending_ctrl_c_cancels_silently_and_other_modes_keep_vim_semantics() {
        let mut editor = Editor::new(Buffer::from_text("count 5\n"));
        for prefix in ["d", "2", "g", " ", "\""] {
            editor.feed_text(prefix);
            assert!(!editor.walker.is_ground(), "pending for {prefix:?}");
            editor.feed(Key::CtrlC);
            assert!(editor.walker.is_ground(), "cancelled {prefix:?}");
            assert!(
                editor.message().is_empty(),
                "pending ctrl-c after {prefix:?} is silent, got {:?}",
                editor.message()
            );
        }
        editor.feed(Key::CtrlW);
        editor.feed(Key::CtrlC);
        assert!(editor.walker.is_ground());
        assert!(editor.message().is_empty());

        // Insert mode: Ctrl-S and Ctrl-Q are silent; Ctrl-C exits to Normal silently.
        editor.feed_text("i");
        assert_eq!(editor.mode(), crate::editor::Mode::Insert);
        editor.feed(Key::CtrlS);
        editor.feed(Key::CtrlQ);
        assert_eq!(editor.mode(), crate::editor::Mode::Insert);
        assert!(editor.message().is_empty());
        editor.feed(Key::CtrlC);
        assert_eq!(editor.mode(), crate::editor::Mode::Normal);
        assert!(editor.message().is_empty());

        // Command line: Ctrl-C still cancels silently.
        editor.feed_text(":q");
        editor.feed(Key::CtrlC);
        assert!(!editor.cmdline.is_open());
        assert!(editor.message().is_empty());

        // Ctrl-X still decrements numbers in Normal mode.
        editor.feed(Key::CtrlX);
        assert_eq!(editor.buf().text().to_string(), "count 4\n");
    }

    #[test]
    fn welcome_enter_opens_last_here_and_does_nothing_when_absent() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("src").join("ledger.rs");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "one\ntwo\nthree\nfour\n").unwrap();

        let mut editor = Editor::new_in(Buffer::from_text(""), directory.path().to_path_buf());
        assert!(editor.welcome_shown());
        editor.feed(Key::Enter);
        assert!(editor.welcome_shown(), "Enter without last_here is a no-op");
        assert!(editor.message().is_empty());

        editor.set_last_here(std::path::PathBuf::from("src/ledger.rs"), 3, 2);
        let cards = crate::editor::paint_view::cards(&editor);
        let last = cards
            .welcome
            .as_ref()
            .and_then(|welcome| welcome.last_here.as_ref())
            .expect("welcome carries last_here");
        assert_eq!(last.dir, "src/");
        assert_eq!(last.name, "ledger.rs");
        assert_eq!(last.line, 3);
        assert_eq!(last.more_buffers, 2);

        editor.feed(Key::Enter);
        let _ = editor.wait_io();
        assert!(!editor.welcome_shown());
        assert_eq!(editor.buf().path.as_deref(), Some(file.as_path()));
        assert_eq!(editor.buf().line_of(editor.head()), 2);
    }

    #[test]
    fn working_tree_summary_counts_unique_changed_and_untracked_files() {
        use std::path::PathBuf;
        use strop_git::{Change, Section, StatusEntry, WorkingTree};

        let entry = |section, change, rel: &str| StatusEntry {
            section,
            change,
            rel: PathBuf::from(rel),
            marker_line: None,
            conflict_count: 0,
        };
        assert_eq!(
            crate::editor::git_work::working_tree_summary(&WorkingTree::default()),
            None
        );
        let tree = WorkingTree {
            entries: vec![
                entry(Section::Staged, Change::Modified, "a.rs"),
                entry(Section::Unstaged, Change::Modified, "a.rs"),
                entry(Section::Unstaged, Change::Deleted, "b.rs"),
                entry(Section::Untracked, Change::Untracked, "new.rs"),
            ],
            ..WorkingTree::default()
        };
        assert_eq!(
            crate::editor::git_work::working_tree_summary(&tree).as_deref(),
            Some("2 changed, 1 new")
        );
    }
}
