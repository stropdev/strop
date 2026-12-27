//! One set of hints, selected by the same owner that receives the next key.
use super::super::{actions::ReviewAction, Editor, InputOwner, Mode};
use super::{chip, cmdline, status};
use strop_core::layout::printable_text;
use strop_paint::{chords, BottomRow, Chip, ChipTone, KeyHint, KeyRow};
use strop_picker::{Field, Kind};

pub fn bottom_row(editor: &Editor) -> Option<BottomRow> {
    if editor.panes().is_empty() || cmdline::is_open(editor) {
        return None;
    }
    Some(match key_row(editor) {
        Some(row) => BottomRow::Keys(row),
        None => BottomRow::Status(status::status_line(editor)),
    })
}

fn hint(keys: &'static str, label: &'static str, rank: u8) -> KeyHint {
    KeyHint {
        keys,
        label: label.into(),
        short: None,
        rank,
    }
}

fn chord(keys: &'static str, short: &'static str, label: &'static str, rank: u8) -> KeyHint {
    KeyHint {
        short: Some((short, label)),
        ..hint(keys, label, rank)
    }
}

fn keys(chip: Chip, hints: Vec<KeyHint>) -> KeyRow {
    KeyRow {
        chip,
        hints,
        context: None,
        pending: None,
        right: None,
        position: None,
        recording: false,
    }
}

fn surface(label: &'static str, hints: Vec<KeyHint>) -> KeyRow {
    keys(
        Chip {
            label,
            tone: ChipTone::Normal,
        },
        hints,
    )
}

fn key_row(editor: &Editor) -> Option<KeyRow> {
    match editor.input_owner() {
        InputOwner::Picker => picker(editor),
        InputOwner::SubstituteConfirm => Some(surface(
            "CONFIRM",
            vec![
                hint("y", "yes", 0),
                hint("n", "no", 0),
                KeyHint {
                    short: Some(("a", "all")),
                    ..hint("a", "all the rest", 1)
                },
                KeyHint {
                    short: Some(("l", "last")),
                    ..hint("l", "this and stop", 1)
                },
                hint("q", "stop", 0),
            ],
        )),
        InputOwner::Terminal => Some(terminal(editor)),
        InputOwner::UndoBrowser
            if editor
                .places
                .undo_browser
                .as_ref()
                .is_some_and(|u| u.browser == editor.current()) =>
        {
            let browser = editor.places.undo_browser.as_ref()?;
            if editor.mode() != Mode::Normal || !editor.walker().idle() {
                return None;
            }
            let mut hints = Vec::new();
            let line = editor.buf().line_of(editor.head());
            if browser.rows.get(line).is_some() {
                hints.push(hint("enter", "restore", 0));
            }
            hints.extend([hint("j k", "move", 1), hint("q", "close", 0)]);
            Some(surface("UNDO", hints))
        }
        // A parked undo browser forwards keys to the current document.
        InputOwner::UndoBrowser | InputOwner::Document => document(editor),
        InputOwner::Cmdline
        | InputOwner::RecoveryOffer
        | InputOwner::HoverCard
        | InputOwner::HunkCard
        | InputOwner::BlameCard => None,
    }
}

fn document(editor: &Editor) -> Option<KeyRow> {
    if editor.mode() == Mode::Insert {
        let menu = editor.completion_menu()?;
        let mut hints = Vec::new();
        let chosen = menu.selected();
        let accepting = menu
            .row(chosen.unwrap_or(0))
            .filter(|item| item.unsupported.is_none() && menu.action_status().is_none());
        if chosen.is_some() {
            if accepting.is_some() {
                hints.push(chord("enter ctrl-y", "enter ^y", "accept", 0));
            }
            hints.push(hint("tab", "next", 1));
        } else if !menu.is_empty() {
            hints.push(hint("tab", "choose", 1));
            if let Some(item) = accepting {
                let (name, _) = item.signature();
                hints.push(KeyHint {
                    label: format!("accept {}", printable_text(name)).into(),
                    ..chord(chords::ACCEPT, "^y", "accept", 0)
                });
            }
        }
        let mut dismiss = chord(chords::DISMISS, "^e", "dismiss", 0);
        if menu.previewing() && menu.prefix().len_bytes() != 0 {
            dismiss.label = format!("back to {}", menu.prefix()).into();
        }
        hints.push(dismiss);
        if chosen.is_none() {
            hints.push(hint("enter", "new line", 2));
        }
        let mut row = keys(chip(editor), hints);
        row.position = Some(format!(
            "{}:{}",
            editor.buf().line_of(editor.head()).saturating_add(1),
            editor.buf().col_of(editor.head()).saturating_add(1)
        ));
        return Some(row);
    }
    if editor.mode() != Mode::Normal {
        return None;
    }
    if editor.directory().is_some() {
        return folder(editor);
    }
    if !editor.walker().idle() {
        return None;
    }
    let current = editor.current();
    if let Some(files) = editor.review.search_files(current) {
        let mut hints = Vec::new();
        if files != 0 {
            let noun = if files == 1 { "file" } else { "files" };
            hints.push(KeyHint {
                label: format!("write {files} {noun}").into(),
                short: Some(("enter", "write")),
                ..hint("enter", "write", 0)
            });
        }
        if editor.review_has_hunks(current) {
            hints.push(hint("]c [c", "hunks", 1));
        }
        hints.push(KeyHint {
            short: Some(("q", "back")),
            ..hint("q", "back to search", 0)
        });
        return Some(surface("REVIEW", hints));
    }
    if editor.review.completed(current) {
        return Some(surface(
            "REVIEW",
            vec![hint("u", "undo", 0), hint("q", "close", 0)],
        ));
    }
    if editor.review.live(current) || editor.filesystem.reviews(current) {
        let mut hints = Vec::new();
        if !editor.review_write_pending(current) {
            for action in editor.review_actions() {
                match action {
                    ReviewAction::Apply => hints.push(hint("enter", "apply", 0)),
                    ReviewAction::Revert => hints.push(hint("u", "revert", 0)),
                    ReviewAction::Cancel => hints.push(hint("q", "cancel", 0)),
                }
            }
        }
        if !hints.iter().any(|h| h.keys == "q") {
            hints.push(hint("q", "close", 0));
        }
        return Some(surface("REVIEW", hints));
    }
    None
}

fn folder(editor: &Editor) -> Option<KeyRow> {
    let folder = editor.directory()?;
    let mut hints = vec![hint("enter", "open", 0)];
    if folder.location.path.parent().is_some() {
        hints.push(hint("-", "up", 0));
    }
    if !editor.buf().readonly {
        let delete = if folder.location.filesystem == strop_workspace::Filesystem::Local {
            "trash"
        } else {
            "delete"
        };
        hints.extend([
            hint("o", "new", 1),
            hint("cw", "rename", 2),
            hint("dd", delete, 3),
        ]);
    }
    hints.push(hint("g.", "dotfiles", 4));
    let mut row = surface("FOLDER", hints);
    if !editor.walker().idle() {
        let pending = status::spec(editor);
        if !pending.is_empty() {
            row.pending = Some(printable_text(pending).into_owned());
        }
    }
    Some(row)
}

fn terminal(editor: &Editor) -> KeyRow {
    let hints = if editor.terminal_prefix_hint().is_some() {
        vec![
            KeyHint {
                short: Some(("ctrl-n", "editor")),
                ..hint("ctrl-n", "back to the editor keys", 0)
            },
            hint("any other key", "sends to child", 1),
        ]
    } else {
        vec![KeyHint {
            short: Some(("ctrl-\\ ctrl-n", "editor")),
            ..hint("ctrl-\\ ctrl-n", "back to the editor keys", 0)
        }]
    };
    let mut row = keys(chip(editor), hints);
    row.context = status::terminal_label(editor);
    row.recording = editor.terminal_capture_enabled();
    row.right = match editor
        .terminal_launch_location(editor.current())
        .and_then(|l| l.filesystem.endpoint())
    {
        Some(endpoint) => Some(printable_text(format!("ssh:{}", endpoint.host())).into_owned()),
        None => editor
            .git()
            .and_then(|git| git.head_branch.as_ref())
            .map(|branch| printable_text(branch.as_str()).into_owned()),
    };
    let (line, col) = editor
        .terminal_frame(editor.current())
        .map_or((1, 1), |frame| {
            (
                usize::from(frame.cursor.row).saturating_add(1),
                usize::from(frame.cursor.column).saturating_add(1),
            )
        });
    row.position = Some(format!("{line}:{col}"));
    row
}

fn picker(editor: &Editor) -> Option<KeyRow> {
    let glue = editor.picker()?;
    let p = &glue.picker;
    if let Some(suggestions) = &glue.suggestions {
        let mut hints = vec![KeyHint {
            short: Some(("enter", "accept")),
            ..hint("enter", "accept suggestion", 0)
        }];
        if suggestions.items.len() > 1 {
            hints.push(hint("↑↓", "choose", 1));
        }
        hints.push(chord("ctrl-c", "^c", "close", 0));
        hints.push(hint("esc", "dismiss", 0));
        return Some(keys(chip(editor), hints));
    }
    let normal = p.input_normal();
    let search = p.kind == Kind::Search;
    let read_only = editor
        .search_scope()
        .is_some_and(|scope| scope.root.local_path().is_none());
    if glue.replacing() {
        let needs_term =
            !glue.has_replace_target() && !glue.query_diagnosed() && !p.input.text().is_empty();
        let mut hints = Vec::new();
        if let Some(count) = glue.review_count() {
            hints.push(KeyHint {
                keys: "enter",
                label: format!("review {count}").into(),
                short: None,
                rank: 0,
            });
        }
        if !read_only {
            hints.push(hint("tab", "field", 1));
        }
        if p.current()
            .is_some_and(|item| matches!(item.payload, strop_picker::Payload::Grep { .. }))
        {
            hints.extend([
                chord("ctrl-x", "^x", "leave out hit", 2),
                chord("ctrl-d", "^d", "file", 3),
            ]);
        }
        // Keep the reason visible even when it cannot share the row with Esc.
        hints.push(hint(
            "esc",
            if normal { "close" } else { "keys" },
            u8::from(needs_term),
        ));
        let mut row = keys(chip(editor), hints);
        if needs_term {
            row.context = Some(("replace needs one search term".into(), String::new()));
        }
        return Some(row);
    }
    let ready = p.error.is_none() && !glue.query_diagnosed() && !glue.partial_coverage;
    let included = p.rows.len() > p.excluded_count();
    let mut hints = Vec::new();
    if glue.search_all_files() {
        return Some(keys(
            chip(editor),
            vec![
                hint("enter", "search all files", 0),
                chord("ctrl-u", "^u", "clear", 1),
                hint("esc", if normal { "close" } else { "keys" }, 0),
            ],
        ));
    }
    let open_row = matches!(p.kind, Kind::Files | Kind::Buffers)
        && p.current().and_then(|item| p.open_row(item)).is_some();
    let can_open = glue.can_accept_row();
    let (enter, accepts) = match p.kind {
        Kind::RemoteAddress => (
            "connect",
            p.error.is_none() && !p.input.text().trim().is_empty(),
        ),
        Kind::RemoteHosts => {
            let label = if p.current().is_some_and(|item| {
                matches!(
                    item.payload,
                    strop_picker::Payload::RemoteConnect(Some(_))
                        | strop_picker::Payload::RemoteDirectory(_)
                )
            }) {
                "connect"
            } else {
                "choose"
            };
            (label, can_open)
        }
        Kind::Theme | Kind::TabSize => ("apply", can_open),
        Kind::Branches => ("switch", can_open),
        Kind::Actions => ("run", can_open),
        Kind::Files
        | Kind::Buffers
        | Kind::Symbols
        | Kind::WorkspaceSymbols
        | Kind::Jumps
        | Kind::Diagnostics
        | Kind::Locations
        | Kind::Search => ("open", can_open),
    };
    if accepts {
        hints.push(hint("enter", enter, 0));
    }
    if glue.can_split() {
        hints.extend([
            KeyHint {
                short: Some(("alt-v", "right")),
                ..hint("alt-v", "split right", 1)
            },
            KeyHint {
                short: Some(("alt-s", "below")),
                ..hint("alt-s", "split below", 1)
            },
        ]);
    }
    if search {
        if !read_only {
            if p.replacement_visible {
                hints.push(hint("tab", "field", 1));
            }
            hints.push(chord(
                "ctrl-t",
                "^t",
                if p.replacement_visible {
                    "hide replace"
                } else {
                    "replace"
                },
                1,
            ));
        }
        if p.current()
            .is_some_and(|item| matches!(item.payload, strop_picker::Payload::Grep { .. }))
        {
            hints.extend([
                chord("ctrl-x", "^x", "toggle hit", 2),
                chord("ctrl-d", "^d", "toggle file", 3),
            ]);
        }
    } else if open_row && ready && glue.rank_pending.is_none() {
        hints.push(chord("ctrl-x", "^x", "close", 0));
    } else if p.rows.len() > 1 {
        hints.push(hint("↑↓", "move", 2));
    }
    if matches!(p.kind, Kind::Search | Kind::Locations | Kind::Diagnostics)
        && ready
        && (p.streaming || included)
    {
        hints.push(chord("ctrl-o", "^o", "collect", 2));
    }
    if !normal
        && !glue.field_keys.register
        && matches!(
            p.kind,
            Kind::Files
                | Kind::Buffers
                | Kind::Jumps
                | Kind::Symbols
                | Kind::WorkspaceSymbols
                | Kind::Actions
                | Kind::TabSize
        )
        && editor.can_paste_picker_yank()
    {
        hints.push(chord("ctrl-r \"", "^r \"", "paste yank", 3));
    }
    let schema = p.kind.schema();
    if !normal
        && !schema.is_plain()
        && p.field == Field::Search
        && glue.query.as_deref().map_or_else(
            || p.input.text().is_empty(),
            |query| strop_picker::query::suggest::has_suggestions(query, p.input.cursor(), schema),
        )
    {
        hints.push(chord("ctrl-space", "^space", "filters", 4));
    }
    hints.push(if open_row {
        chord("ctrl-c", "^c", "cancel", 2)
    } else {
        chord("ctrl-c", "^c", "close", 0)
    });
    hints.push(hint("esc", if normal { "close" } else { "keys" }, 0));
    Some(keys(chip(editor), hints))
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_core::{frontend_input::Key, Buffer};

    fn hints(editor: &Editor, owner: &str) -> Vec<(&'static str, std::borrow::Cow<'static, str>)> {
        let Some(BottomRow::Keys(row)) = bottom_row(editor) else {
            panic!("expected {owner} keys: {}", editor.message())
        };
        assert_eq!(row.chip.label, owner);
        row.hints.into_iter().map(|h| (h.keys, h.label)).collect()
    }

    #[test]
    fn command_question_and_document_take_turns() {
        for answer in ["y", "n", "a", "q", "l"] {
            let mut e = Editor::new_in(Buffer::from_text("a a\n"), "/project".into());
            e.feed_text(":s/a/X/gc");
            assert!(bottom_row(&e).is_none());
            e.feed(Key::Enter);
            let offered = hints(&e, "CONFIRM");
            assert_eq!(
                offered,
                [
                    ("y", "yes".into()),
                    ("n", "no".into()),
                    ("a", "all the rest".into()),
                    ("l", "this and stop".into()),
                    ("q", "stop".into()),
                ]
            );
            assert!(offered.iter().any(|(key, _)| *key == answer));
            let first = e.confirm_range().unwrap();
            e.feed_text(answer);
            assert_ne!(e.confirm_range(), Some(first));
            if e.confirm_range().is_some() {
                e.feed(Key::Esc);
            }
            assert!(matches!(bottom_row(&e), Some(BottomRow::Status(_))));
        }
    }

    #[test]
    fn confirm_key_row_shortens_then_drops_secondary_keys_when_narrow() {
        let mut e = Editor::new_in(Buffer::from_text("a a\n"), "/project".into());
        e.feed_text(":s/a/X/gc<cr>");
        let Some(BottomRow::Keys(row)) = bottom_row(&e) else {
            panic!("expected CONFIRM keys")
        };
        let labels = |columns| {
            strop_paint::keyrow::fit(&row, columns)
                .into_iter()
                .filter_map(|piece| match piece {
                    strop_paint::keyrow::Piece::Quiet(label) => Some(label),
                    strop_paint::keyrow::Piece::Chip(_, _)
                    | strop_paint::keyrow::Piece::Gap(_)
                    | strop_paint::keyrow::Piece::Name(_)
                    | strop_paint::keyrow::Piece::Keys(_)
                    | strop_paint::keyrow::Piece::Position(_)
                    | strop_paint::keyrow::Piece::Recording => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(100),
            ["yes", "no", "all the rest", "this and stop", "stop"]
        );
        assert_eq!(
            labels(80),
            ["yes", "no", "all the rest", "this and stop", "stop"]
        );
        assert_eq!(labels(50), ["yes", "no", "all", "last", "stop"]);
        assert_eq!(labels(48), ["yes", "no", "stop"]);
    }

    #[test]
    fn files_navigation_paste_suggestions_and_both_escapes_are_live() {
        let root = tempfile::tempdir().unwrap();
        for name in ["one", "two"] {
            std::fs::write(root.path().join(name), "ok\n").unwrap();
        }
        let mut e = Editor::new_in(Buffer::from_text("one\n"), root.path().to_owned());
        e.feed_text("yiw");
        e.open_picker(strop_picker::Listing::Files);
        e.wait_picker();
        let offered = hints(&e, "FILES");
        assert_eq!(
            offered,
            [
                ("enter", "open".into()),
                ("alt-v", "split right".into()),
                ("alt-s", "split below".into()),
                ("↑↓", "move".into()),
                ("ctrl-r \"", "paste yank".into()),
                ("ctrl-space", "filters".into()),
                ("ctrl-c", "close".into()),
                ("esc", "keys".into())
            ]
        );
        e.feed(Key::Down);
        assert_eq!(e.picker().unwrap().picker.selected, 1);
        e.feed(Key::Up);
        assert_eq!(e.picker().unwrap().picker.selected, 0);
        e.feed(Key::CtrlSpace);
        assert_eq!(
            hints(&e, "FILES"),
            [
                ("enter", "accept suggestion".into()),
                ("↑↓", "choose".into()),
                ("ctrl-c", "close".into()),
                ("esc", "dismiss".into())
            ]
        );
        e.feed(Key::Down);
        assert_eq!(
            e.picker().unwrap().suggestions.as_ref().unwrap().selected,
            1
        );
        e.feed(Key::Esc);
        assert_eq!(hints(&e, "FILES"), offered);
        e.feed(Key::CtrlR);
        e.feed(Key::Char('"'));
        e.wait_picker();
        assert_eq!(e.picker().unwrap().picker.input.text(), "one");
        assert!(!hints(&e, "FILES").contains(&("ctrl-space", "filters".into())));
        e.feed(Key::Home);
        assert!(hints(&e, "FILES").contains(&("ctrl-space", "filters".into())));
        e.feed(Key::Enter);
        e.wait_io().unwrap();
        assert_eq!(
            e.buf().path.as_deref(),
            Some(root.path().join("one").as_path())
        );
        e.open_picker(strop_picker::Listing::Files);
        e.feed(Key::CtrlSpace);
        e.feed(Key::Enter);
        assert!(e.picker().unwrap().picker.input.text().ends_with(':'));
        e.feed(Key::Esc);
        assert_eq!(hints(&e, "FILES").last(), Some(&("esc", "close".into())));
        e.feed(Key::Esc);
        assert!(!e.picker_open());
    }

    #[test]
    fn multiline_yanks_are_not_offered_to_a_single_line_field() {
        let mut e = Editor::new_in(Buffer::from_text("one\ntwo\n"), "/project".into());
        e.feed_text("2yy");
        e.open_picker(strop_picker::Listing::Buffers);
        assert!(!hints(&e, "BUFFERS").contains(&("ctrl-r \"", "paste yank".into())));
    }

    #[test]
    fn search_exclusions_gate_collection_and_review_actions() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("hit.txt");
        std::fs::write(&file, "alpha foo\n").unwrap();
        let mut e = Editor::new_in(Buffer::from_text(""), root.path().to_owned());
        e.open_fixture(&file).unwrap();
        e.open_search(false);
        e.paste_bracketed("foo");
        e.wait_picker();
        let offered = hints(&e, "SEARCH");
        for hint in [
            ("alt-v", "split right".into()),
            ("alt-s", "split below".into()),
            ("ctrl-x", "toggle hit".into()),
            ("ctrl-d", "toggle file".into()),
            ("ctrl-t", "replace".into()),
            ("ctrl-o", "collect".into()),
        ] {
            assert!(offered.contains(&hint));
        }
        for key in [Key::CtrlX, Key::CtrlD] {
            e.feed(key);
            assert!(!hints(&e, "SEARCH").contains(&("ctrl-o", "collect".into())));
            e.feed(key);
            assert!(hints(&e, "SEARCH").contains(&("ctrl-o", "collect".into())));
        }
        e.feed(Key::CtrlT);
        e.paste_bracketed("bar");
        assert!(hints(&e, "SEARCH").contains(&("tab", "field".into())));
        e.feed(Key::Tab);
        assert!(hints(&e, "SEARCH").contains(&("enter", "open".into())));
        e.feed(Key::Tab);
        assert!(hints(&e, "SEARCH").contains(&("enter", "review 1".into())));
        for key in [Key::CtrlX, Key::CtrlD] {
            e.feed(key);
            assert!(!hints(&e, "SEARCH").iter().any(|(key, _)| *key == "enter"));
            e.feed(key);
            assert!(hints(&e, "SEARCH").contains(&("enter", "review 1".into())));
        }
        assert!(!hints(&e, "SEARCH")
            .iter()
            .any(|(key, _)| key.starts_with("alt-")));
        e.feed_text("<a-v><a-s>");
        assert!(hints(&e, "SEARCH").contains(&("enter", "review 1".into())));
        assert!(!e.input_normal());
        e.feed(Key::Enter);
        e.wait_io().unwrap();
        assert_eq!(
            hints(&e, "REVIEW"),
            [
                ("enter", "write 1 file".into()),
                ("]c [c", "hunks".into()),
                ("q", "back to search".into())
            ]
        );
        e.feed(Key::Enter);
        e.wait_io().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "alpha bar\n");
        assert_eq!(e.message(), "Replaced 1 in 1 file, all written.");
        e.feed_text(" a");
        e.wait_picker();
        e.feed(Key::Enter);
        e.wait_io().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "alpha foo\n");
    }

    #[test]
    fn remote_search_never_promises_replacement() {
        let mut e = Editor::new_in(Buffer::from_text(""), "/project".into());
        let root = strop_workspace::ResourceLocation::remote(
            strop_workspace::RemoteEndpoint::parse("ssh://fixture").unwrap(),
            "/srv/app".into(),
        );
        e.open_search_in(crate::editor::picker::SearchScope { root }, false);
        assert_eq!(
            hints(&e, "SEARCH"),
            [
                ("ctrl-space", "filters".into()),
                ("ctrl-c", "close".into()),
                ("esc", "keys".into())
            ]
        );
    }

    #[test]
    fn folder_keys_follow_the_active_entry_and_draft() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("child")).unwrap();
        std::fs::write(root.path().join("child/file"), "ok\n").unwrap();
        let mut e = Editor::new_in(Buffer::from_text(""), root.path().to_owned());
        e.feed_text(":e child<cr>");
        e.wait_io().unwrap();
        let expected = [
            ("enter", "open".into()),
            ("-", "up".into()),
            ("o", "new".into()),
            ("cw", "rename".into()),
            ("dd", "trash".into()),
            ("g.", "dotfiles".into()),
        ];
        assert_eq!(hints(&e, "FOLDER"), expected);
        let Some(BottomRow::Keys(row)) = bottom_row(&e) else {
            panic!("expected FOLDER keys");
        };
        assert_eq!(row.context, None);
        assert_eq!(row.right, None);
        assert_eq!(row.position, None);
        assert_eq!(row.pending, None);
        // Pending count or key stays on the FOLDER row at the right.
        e.feed_text("2d");
        let Some(BottomRow::Keys(pending_row)) = bottom_row(&e) else {
            panic!("expected FOLDER keys with pending count");
        };
        assert_eq!(pending_row.chip.label, "FOLDER");
        assert_eq!(pending_row.pending.as_deref(), Some("2d"));
        e.feed(Key::Esc);
        let hidden = e.directory().unwrap().show_hidden;
        e.feed_text("g.");
        e.wait_io().unwrap();
        assert_ne!(e.directory().unwrap().show_hidden, hidden);
        e.feed_text("-");
        e.wait_io().unwrap();
        assert_eq!(e.directory().unwrap().location.path, root.path());
        e.feed(Key::Enter);
        e.wait_io().unwrap();
        e.feed_text("onew.txt<esc>");
        assert_eq!(hints(&e, "FOLDER"), expected);
        e.feed_text(":w<cr>");
        e.wait_io().unwrap();
        assert!(hints(&e, "REVIEW").contains(&("q", "cancel".into())));
        e.feed_text("q");
        assert!(e.directory().is_some());
        assert!(!root.path().join("child/new.txt").exists());
    }

    #[test]
    fn undo_browser_shows_its_keys_and_cards_do_not_take_the_row() {
        let mut e = Editor::new_in(Buffer::from_text("one\n"), "/project".into());
        e.feed_text("A!<esc>A?<esc> u");
        assert_eq!(
            hints(&e, "UNDO"),
            [
                ("enter", "restore".into()),
                ("j k", "move".into()),
                ("q", "close".into())
            ]
        );
        e.feed_text("j");
        assert!(hints(&e, "UNDO").contains(&("enter", "restore".into())));
        e.feed_text("kq");
        assert!(matches!(bottom_row(&e), Some(BottomRow::Status(_))));
        e.fixture_set_hover_card(Some("docs".into())).unwrap();
        assert!(matches!(bottom_row(&e), Some(BottomRow::Status(_))));
    }

    #[test]
    fn terminal_key_row_advertises_escape_chord_and_ignores_program_title() {
        use strop_core::frontend_input::{Input, KeyCode, KeyEvent, Modifiers};
        use strop_git::{GitContext, RepoTarget};
        use strop_terminal::model::{Phase, Style};

        let mut e = Editor::new_in(Buffer::from_text("origin\n"), "/w".into());
        e.fixture_set_git(Some(GitContext {
            repo: RepoTarget::Local {
                workdir: "/w".into(),
            },
            head_sha: None,
            head_branch: Some("main".into()),
        }));
        let doc = e.terminal_fixture_at(
            strop_workspace::ResourceLocation::local("/w/tally".into()),
            &[("$ ", Style::default())],
            Phase::Running,
        );
        // Normal mode on a terminal buffer uses the ordinary modeline, never the key row.
        let Some(BottomRow::Status(status)) = bottom_row(&e) else {
            panic!("expected Normal status row on terminal buffer");
        };
        assert_eq!(status.mode_chip.label, "NORMAL");
        assert_eq!(status.name, "sh");
        assert_eq!(
            status.terminal.as_deref().map(|t| t.folder.as_str()),
            Some("in tally")
        );

        // Entering TERMINAL mode switches the bottom row to the shared KeyRow.
        e.feed_text("i");
        assert_eq!(e.input_owner(), InputOwner::Terminal);
        e.terminal_fixture_title(doc, "spoofed-child-title");
        assert_eq!(e.terminal_title(doc), Some("spoofed-child-title"));
        let Some(BottomRow::Keys(row)) = bottom_row(&e) else {
            panic!("expected TERMINAL key row");
        };
        assert_eq!(row.chip.label, "TERMINAL");
        assert_eq!(row.chip.tone, ChipTone::Terminal);
        assert_eq!(row.context, Some(("sh".into(), "in tally".into())));
        assert_eq!(row.right.as_deref(), Some("main"));
        assert_eq!(row.position.as_deref(), Some("1:1"));
        assert_eq!(
            row.hints,
            vec![KeyHint {
                keys: "ctrl-\\ ctrl-n",
                label: "back to the editor keys".into(),
                short: Some(("ctrl-\\ ctrl-n", "editor")),
                rank: 0,
            }]
        );

        // While Ctrl-\ pends, the row offers Ctrl-N at rank 0 and fallthrough at rank 1.
        let ctrl = |editor: &mut Editor, ch: char| {
            let code = KeyCode::Char(ch);
            editor.handle_app_event(crate::editor::events::Request::Input(Input::Key(
                KeyEvent {
                    code,
                    modifiers: Modifiers {
                        control: true,
                        ..Default::default()
                    },
                    ..KeyEvent::press(code)
                },
            )));
        };
        ctrl(&mut e, '\\');
        let Some(BottomRow::Keys(pending)) = bottom_row(&e) else {
            panic!("expected pending TERMINAL key row");
        };
        assert_eq!(
            pending.hints,
            vec![
                KeyHint {
                    keys: "ctrl-n",
                    label: "back to the editor keys".into(),
                    short: Some(("ctrl-n", "editor")),
                    rank: 0,
                },
                hint("any other key", "sends to child", 1),
            ]
        );

        // Completing Ctrl-N returns to Normal mode and the ordinary modeline.
        ctrl(&mut e, 'n');
        assert_eq!(e.input_owner(), InputOwner::Document);
        assert!(matches!(bottom_row(&e), Some(BottomRow::Status(_))));
    }
}
