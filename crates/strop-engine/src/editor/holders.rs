//! The position-holder registry (`docs/specs/positions.md`). After a
//! document's text changes, `remap` moves every holder that refers to it,
//! each by the rule the spec gives it. It destructures the whole editor
//! without `..`: a new field does not compile until it is named here, either
//! as a holder this function moves or as one that holds no position.
//!
//! Holders still moved by their own command (selections in `cursor.rs` and
//! `structural_indent.rs`, snippet stops) are listed
//! in the spec's Migration table; the reachability test below keeps that
//! list from growing.

use strop_core::id::DocumentId;
use strop_core::Buffer;

use super::{places, Editor};

/// One applied edit, in the coordinates it addressed, with what the buffer
/// knew about its lines before the text changed.
#[derive(Debug, Clone, Copy)]
pub(super) struct Applied {
    pub(super) start: usize,
    pub(super) old_end: usize,
    pub(super) new_end: usize,
    /// It began in column 0.
    pub(super) starts_line: bool,
    /// It ended in column 0.
    pub(super) whole_lines: bool,
    /// The text it inserted ends in a line break.
    pub(super) ends_in_break: bool,
    /// The rows it spanned before and after.
    pub(super) old_row: usize,
    pub(super) new_row: usize,
    /// It only inserted whole lines at column 0.
    pub(super) opens_lines: bool,
}

impl Applied {
    pub(super) fn of(buffer: &Buffer, changes: &[strop_core::Change]) -> Vec<Self> {
        changes
            .iter()
            .map(|change| {
                let (start, old_end, new_end) = change.extent();
                let ends_in_break = buffer
                    .inserted_text(change)
                    .is_some_and(|text| text.ends_with('\n'));
                Self {
                    start,
                    old_end,
                    new_end,
                    starts_line: change.edit.start_point.1 == 0,
                    whole_lines: change.edit.old_end_point.1 == 0,
                    ends_in_break,
                    old_row: change.edit.old_end_point.0,
                    new_row: change.edit.new_end_point.0,
                    opens_lines: change.edit.start_point.1 == 0
                        && change.edit.start_byte == change.edit.old_end_byte
                        && ends_in_break,
                }
            })
            .collect()
    }

    fn extent(&self) -> (usize, usize, usize) {
        (self.start, self.old_end, self.new_end)
    }
}

/// Move every holder of `id` through `edits`. Called by
/// `transact::settle` and by nothing else.
/// `position_through` maps one offset through a journal slice.
pub(super) fn remap(
    editor: &mut Editor,
    id: DocumentId,
    edits: &[Applied],
    changes: &[strop_core::Change],
    is_journal: bool,
    position_through: &impl Fn(usize, &[(usize, usize, usize)]) -> usize,
) {
    let journal: Vec<(usize, usize, usize)> = edits.iter().map(Applied::extent).collect();
    let map = |offset| position_through(offset, &journal);
    // Return views live in other documents: jump records, return
    // points, search origins and saved folder views, each `Point`.
    editor.map_navigation_records(id, map);
    let Editor {
        // moved here
        world:
            crate::world::World {
                windows:
                    crate::world::tabs::Windows {
                        panes,
                        tabs,
                        active_pane: _,
                    },
                docs,
                mru: _,
                cwd: _,
                workspaces: _,
                mode: _,
                config: _,
                state_dir: _,
                session_policy: _,
                view_rows: _,
                message: _,
                diagnostics: _,
                tape: _,
                focus_epoch: _,
                finishing: _,
                generation: _,
                should_quit: _,
                needs_repaint: _,
                in_session: _,
                ctl_socket: _,
            },
        editing:
            super::editing::EditingState {
                places:
                    places::Places {
                        marks,
                        last_visual,
                        last_insert_pos,
                        syntax_expand_stack,
                        // no position of a document's text, or derived state
                        undo_browser: _,
                        selecting: _,
                        change_idx: _,
                        last_here: _,
                    },
                walker: _,
                insert_session: _,
                repeat: _,
                user_keys: _,
            },
        collect:
            super::collections::CollectState {
                collections,
                excerpts: _,
                changes: _,
                review: _,
                build: _,
            },
        cmdline,
        // moved by `map_navigation_records`, above
        picker: _,
        // hold no position of a document's text, or are derived state
        // keyed by revision, or are moved by their own service
        files: _,
        completion: _,
        scheduler: _,
        git: _,
        feedback: _,
        lane: _,
        lsp_state: _,
        analysis: _,
        shell: _,
        clipboard: _,
        view: _,
    } = editor;
    // Vim: a mark goes with its line. A deletion that starts in
    // column 1 and ends in column 1 took the mark's line with it. Each
    // edit is judged in the coordinates it addressed (its own start
    // point, the mark followed through the edits before it), so a batch
    // of several edits decides like the same edits made one by one.
    marks.retain(|_, (owner, position)| {
        if *owner != id {
            return true;
        }
        move_mark(position, edits, is_journal, position_through)
    });
    // `gv` and `gi` remember rows of one document; their lines follow
    // lines inserted and deleted in it as in Vim.
    for edit in edits {
        for place in last_visual
            .iter_mut()
            .filter(|last| last.document == id)
            .flat_map(|last| [&mut last.anchor, &mut last.head])
            .chain(
                last_insert_pos
                    .iter_mut()
                    .filter(|(document, _)| *document == id)
                    .map(|(_, at)| at),
            )
        {
            place.through_edit(edit.old_row, edit.new_row, edit.opens_lines);
        }
    }
    syntax_expand_stack.clear();
    for pane in panes.iter_mut().filter(|pane| pane.doc == id) {
        pane.sels.map_positions(map);
    }
    // a parked pane is an inactive one
    for pane in tabs.panes_mut() {
        if pane.doc == id {
            pane.sels.map_positions(map);
        }
    }
    // A collection view is a holder of its own excerpt geometry: edits the
    // view's sources produced move its spans and row counters here.
    if let Some(collection) = collections.get_mut(&id) {
        if matches!(
            collection.projecting,
            Some(super::collections::Projection::Splice)
        ) {
            collection.map_view_changes(changes);
        }
    }
    for collection in collections.values_mut() {
        let writing = collection.writing;
        for excerpt in &mut collection.excerpts {
            if excerpt.source != id {
                continue;
            }
            for anchor in &mut excerpt.hit_anchors {
                *anchor = map(*anchor);
            }
            // Spans and matches are decided per edit, in the
            // coordinates that edit addressed. An excerpt is whole
            // source lines, so its end is column 1 of the line below:
            // an edit there belongs to that line (0108 B4) — unless the
            // view wrote it through this excerpt (a line opened, typed
            // or restored by undo at the excerpt's end), or the end is
            // in mid-line (a last line without a newline goes on).
            for edit in edits {
                (excerpt.start, excerpt.end) = strop_kernel::editmap::map_span(
                    excerpt.start,
                    excerpt.end,
                    edit.start,
                    edit.old_end,
                    edit.new_end,
                    writing || !edit.starts_line,
                );
                move_matches(&mut excerpt.matches, edit, is_journal, position_through);
            }
        }
    }
    // `:g` lines still to visit: a `LineSet`.
    if let Some(document) = docs.get(id) {
        let marked: Vec<(usize, usize, usize, bool)> = edits
            .iter()
            .map(|edit| (edit.start, edit.old_end, edit.new_end, edit.ends_in_break))
            .collect();
        cmdline.ex.marked.map_edits(id, &marked, document.buf());
    }
}

/// Move a mark through the edits of its document; `false` when its line was
/// deleted.
fn move_mark(
    position: &mut usize,
    edits: &[Applied],
    is_journal: bool,
    position_through: &impl Fn(usize, &[(usize, usize, usize)]) -> usize,
) -> bool {
    let mut at = *position;
    for edit in edits {
        let Some(mapped) = strop_kernel::anchors::map_mark(
            at,
            edit.start,
            edit.old_end,
            edit.new_end,
            edit.starts_line,
            edit.whole_lines,
        ) else {
            return false;
        };
        at = if is_journal {
            mapped
        } else {
            position_through(at, &[edit.extent()])
        };
    }
    *position = at;
    true
}

/// Move an excerpt's query hits through one edit; a hit the edit cut into
/// is dropped.
fn move_matches(
    matches: &mut Vec<(usize, usize)>,
    edit: &Applied,
    is_journal: bool,
    position_through: &impl Fn(usize, &[(usize, usize, usize)]) -> usize,
) {
    let map = |offset| position_through(offset, &[edit.extent()]);
    matches.retain_mut(|(start, length)| {
        let Some((mapped_start, mapped_len)) = strop_kernel::anchors::map_fragile_span(
            *start,
            *length,
            edit.start,
            edit.old_end,
            edit.new_end,
        ) else {
            return false;
        };
        if is_journal {
            *start = mapped_start;
            *length = mapped_len;
        } else {
            let finish = start.saturating_add(*length);
            let mapped = map(*start);
            *length = map(finish).saturating_sub(mapped);
            *start = mapped;
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_core::frontend_input::Key;

    /// `POS-2`: a holder names the document its positions refer to and moves
    /// only with that document's edits.
    #[test]
    fn a_holder_moves_with_its_own_documents_edits_and_no_other() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first.txt");
        let second = directory.path().join("second.txt");
        std::fs::write(&first, "one\ntwo\nthree\nfour\n").unwrap();
        std::fs::write(&second, "x\ny\n").unwrap();
        let mut editor = Editor::new(crate::editor::test_support::open_buffer(&first).unwrap());
        let first_id = editor.current();
        editor.feed_text("jjgma"); // a mark on `three`
        editor.feed_text("jVj"); // a Visual area
        editor.feed(Key::Esc);
        editor.feed_text("A!"); // an Insert caret
        editor.feed(Key::Esc);
        editor.feed_text("Ggg"); // jump records
        let held = |editor: &Editor| {
            (
                editor.editing.places.marks[&'a'],
                format!("{:?}", editor.editing.places.last_visual),
                format!("{:?}", editor.editing.places.last_insert_pos),
            )
        };
        let jumps = |editor: &Editor| -> Vec<usize> {
            editor.world.windows.panes[0]
                .jumps
                .entries
                .iter()
                .filter(|record| record.document == first_id)
                .map(|record| record.offset)
                .collect()
        };
        assert!(jumps(&editor).contains(&18));
        let before = held(&editor);
        assert_eq!(before.0 .0, first_id);

        editor.feed_text(&format!(":tabe {}<cr>", second.display()));
        editor.wait_io().unwrap();
        assert_ne!(editor.current(), first_id);
        editor.feed_text("ggxddp");
        assert_eq!(
            held(&editor),
            before,
            "an edit of another document moved a holder"
        );
        // `G` left a record at the last line (byte 18); the edits above are
        // in another document, so it is where it was
        assert!(
            jumps(&editor).contains(&18),
            "an edit of another document moved a jump record: {:?}",
            jumps(&editor)
        );

        editor.feed_text("gT");
        assert_eq!(editor.current(), first_id);
        let line = editor.buf().line_of(before.0 .1);
        editor.feed_text("ggOabove<esc>");
        let after = held(&editor);
        assert_eq!(
            editor.buf().line_of(after.0 .1),
            line + 1,
            "its own document's edit moves the mark with its line"
        );
        assert_ne!(after.1, before.1, "and the Visual area");
        assert_ne!(after.2, before.2, "and the Insert caret");
    }

    /// `POS-11`: a holder whose rule is `Dropped` is never read after an
    /// edit it did not make.
    #[test]
    fn a_prompt_a_confirmation_and_an_occurrence_session_end_with_a_foreign_edit() {
        let mut editor = Editor::new(Buffer::from_text("a one\na two\na three\n"));
        let document = editor.current();
        let revision = editor.buf().revision();

        // the prompt's origin pane
        editor.feed_text(":");
        assert!(editor.cmdline.line().is_some());
        editor
            .apply(
                document,
                revision,
                vec![strop_core::Replacement::new(
                    strop_core::Range::charwise(0, 0),
                    "z",
                )],
                false,
            )
            .unwrap();
        assert!(
            editor.cmdline.line().is_none(),
            "the prompt outlived an edit it did not make"
        );

        // a `:s///c` question
        editor.feed_text(":%s/a/b/c<cr>");
        assert!(editor.cmdline.ex.confirm.is_some());
        let at = editor.buf().len_bytes();
        editor.fixture_insert(at, "tail\n");
        editor.feed(Key::Char('y'));
        assert!(
            editor.cmdline.ex.confirm.is_none(),
            "the question outlived an edit it did not make"
        );
        assert!(
            editor.buf().text().to_string().starts_with("za one"),
            "and no answer landed in the changed text: {:?}",
            editor.buf().text().to_string()
        );

        // an occurrence session: with no edit between, a second call adds a
        // second occurrence; after a foreign edit it starts over
        let mut editor = Editor::new(Buffer::from_text("foo a\nfoo b\nfoo c\n"));
        editor.occurrence_next_pub();
        editor.occurrence_next_pub();
        assert_eq!(editor.sels().count(), 2);
        let at = editor.buf().len_bytes();
        editor.fixture_insert(at, "more\n");
        editor.occurrence_next_pub();
        assert_eq!(
            editor.sels().count(),
            1,
            "the session outlived an edit it did not make"
        );
    }

    /// `POS-1`, the reachability half: nothing outside `remap` and the sites
    /// the spec's Migration table still lists moves a holder. The list only
    /// shrinks: a new site fails here until it goes through `remap`.
    #[test]
    fn only_remap_and_the_listed_sites_move_holders() {
        const MOVES: &[&str] = &[
            "map_positions(",
            "map_navigation_records(",
            ".through_edit(",
        ];
        // each with the Migration row that retires it
        const LISTED: &[(&str, &str)] = &[
            (
                "cursor.rs",
                "selections are also moved by the command (D-009)",
            ),
            (
                "collections/view_positions.rs",
                "the collection rebuild is a Change::Snapshot (#497 step 4)",
            ),
            ("jumps.rs", "the navigation records' mover, called by remap"),
        ];
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    out.push(path);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/editor");
        let mut files = Vec::new();
        walk(&root, &mut files);
        let mut stray = Vec::new();
        for file in files {
            let relative = file
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let name = relative.as_str();
            if name == "holders.rs" || name.contains("tests") || name.ends_with("_tests.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&file).unwrap();
            let production = text.split("#[cfg(test)]").next().unwrap_or("");
            let moves = production
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .any(|line| MOVES.iter().any(|call| line.contains(call)));
            if moves && !LISTED.iter().any(|(listed, _)| *listed == name) {
                stray.push(relative);
            }
        }
        assert!(
            stray.is_empty(),
            "these move position holders outside `remap`; route them through it or \
             list them with the Migration row that retires them: {stray:?}"
        );
    }
}
