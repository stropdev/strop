//! `:ls`, `:b`, `:bn`, `:bp`, `:bd`, `:q`, `:qa`, `:reg`, `:marks`, `:wa`, `:wqa`.

use super::super::{buffer_listing, mark_listing, register_listing};
use super::{editor, text, three_buffers};
use strop_core::Buffer;

use crate::editor::{paint_view::echo_view, Editor};

fn assert_warning(e: &Editor, message: &str, hints: &[(&str, &str)]) {
    assert!(!e.should_quit());
    let echo = echo_view(e).unwrap();
    assert_eq!(echo.kind, crate::view::EchoKind::Warning);
    assert_eq!(echo.text, message);
    assert_eq!(
        echo.hints
            .iter()
            .map(|h| (h.keys, h.label.as_ref()))
            .collect::<Vec<_>>(),
        hints
    );
}

#[test]
fn ls_lists_number_flags_name_and_line_in_vims_columns() {
    let (mut e, [_, b, _]) = three_buffers();
    e.feed_text(":b 2<cr>ox<esc>");
    assert_eq!(e.current(), b);
    assert_eq!(
        buffer_listing(&e, false),
        concat!(
            "  1 #h   \"a.txt\"                        line 1\n",
            "  2 %a + \"b.txt\"                        line 2\n",
            "  3  h   \"src/lib.rs\"                   line 0\n",
        )
    );
}

#[test]
fn ls_opens_a_readonly_listing_and_leaves_itself_out_of_it() {
    let (mut e, [a, _, _]) = three_buffers();
    e.feed_text(":ls<cr>");
    assert!(e.buf().readonly);
    assert_eq!(e.buf().name.as_deref(), Some("buffers"));
    assert_eq!(text(&e).lines().count(), 3);
    // the listing is unlisted, like Vim's help; `:ls!` shows it with `u`
    let all = buffer_listing(&e, true);
    assert!(all.contains("u%a=  \"buffers\""), "{all}");
    e.feed_text(":q<cr>");
    assert_eq!(e.current(), a);
}

#[test]
fn b_goes_by_number_by_exact_name_and_by_unique_fragment() {
    let (mut e, [a, b, c]) = three_buffers();
    e.feed_text(":b 3<cr>");
    assert_eq!(e.current(), c);
    e.feed_text(":b a.txt<cr>");
    assert_eq!(e.current(), a);
    e.feed_text(":b lib<cr>");
    assert_eq!(e.current(), c);
    e.feed_text(":2b<cr>");
    assert_eq!(e.current(), b);
    e.feed_text(":b #<cr>");
    assert_eq!(e.current(), c);
}

#[test]
fn b_refuses_an_ambiguous_or_unknown_name_and_stays_put() {
    let (mut e, [a, _, _]) = three_buffers();
    e.feed_text(":b txt<cr>");
    assert_eq!(e.message(), "more than one match for txt");
    assert_eq!(e.current(), a);
    e.feed_text(":b nope<cr>");
    assert_eq!(e.message(), "no matching buffer for nope");
    e.feed_text(":b 9<cr>");
    assert_eq!(e.message(), "buffer 9 does not exist");
    assert_eq!(e.current(), a);
}

#[test]
fn bn_and_bp_step_in_number_order_and_wrap() {
    let (mut e, [a, b, c]) = three_buffers();
    e.feed_text(":bn<cr>");
    assert_eq!(e.current(), b);
    e.feed_text(":bn<cr>:bn<cr>");
    assert_eq!(e.current(), a);
    e.feed_text(":bp<cr>");
    assert_eq!(e.current(), c);
    e.feed_text(":bN<cr>");
    assert_eq!(e.current(), b);
    e.feed_text(":2bn<cr>");
    assert_eq!(e.current(), a);
}

#[test]
fn bd_deletes_another_buffer_in_place_and_numbers_stay_put() {
    let (mut e, [a, b, c]) = three_buffers();
    e.feed_text("$");
    let head = e.head();
    e.feed_text(":bd 2<cr>");
    assert!(e.world.docs.get(b).is_none());
    assert_eq!(e.current(), a);
    assert_eq!(e.head(), head, "the window did not move");
    // the third buffer is still number 3
    e.feed_text(":b 3<cr>");
    assert_eq!(e.current(), c);
    e.feed_text(":bd<cr>");
    assert!(e.world.docs.get(c).is_none());
    assert_eq!(e.current(), a);
}

#[test]
fn jumping_to_a_mark_in_a_deleted_buffer_leaves_the_window_alone() {
    let (mut e, [a, _, _]) = three_buffers();
    e.feed_text(":b 2<cr>gma:b 1<cr>$:bd 2<cr>");
    let head = e.head();
    e.feed_text("`a");
    assert_eq!(e.message(), "mark a is no longer available");
    assert_eq!(e.current(), a);
    assert_eq!(e.head(), head);
}

#[test]
fn bd_keeps_a_modified_buffer_unless_forced() {
    let (mut e, [a, b, _]) = three_buffers();
    e.feed_text(":b 2<cr>x:b 1<cr>");
    e.feed_text(":bd 2<cr>");
    assert_eq!(e.doc(b).buf().text(), "eta\n");
    assert_eq!(e.current(), a);
    // A :q! hint here would discard a.txt, not the refused b.txt.
    assert_warning(&e, "b.txt has unsaved changes.", &[(":ls", "buffers")]);
    e.feed_text(":bd! 2<cr>");
    assert!(e.world.docs.get(b).is_none());
    assert_eq!(e.current(), a);
}

#[test]
fn quit_names_only_the_buffer_it_would_release() {
    let (mut e, [a, _, c]) = three_buffers();
    e.feed_text("x:b 3<cr>x:vs<cr>:q<cr>");
    assert_eq!(
        e.panes().len(),
        1,
        "a split closes without losing its document"
    );
    e.feed_text(":q<cr>");
    assert_warning(
        &e,
        "src/lib.rs has unsaved changes.",
        &[(":wq", "save and quit"), (":q!", "discard")],
    );
    assert_eq!(e.current(), c);
    assert_eq!(text(&e), "amma\n");
    e.feed_text(":q!<cr>");
    assert!(e.world.docs.get(c).is_none());
    assert_eq!(e.doc(a).buf().text(), "lpha\n");
}

#[test]
fn quit_all_counts_hidden_edits_and_checks_writability_past_the_third_name() {
    let (mut e, [a, b, c]) = three_buffers();
    let d = super::add_file(&mut e, std::path::Path::new("/project/d.txt"), "delta\n");
    e.feed_text("x:b 2<cr>x:b 3<cr>x:b 4<cr>x:qa<cr>");
    assert_warning(
        &e,
        "a.txt, b.txt, src/lib.rs and 1 more have unsaved changes.",
        &[(":wqa", "save and quit"), (":qa!", "discard")],
    );
    e.feed_text(":enew<cr>idraft<esc>:qa<cr>");
    assert_warning(
        &e,
        "a.txt, b.txt, src/lib.rs and 2 more have unsaved changes.",
        &[(":ls", "buffers"), (":qa!", "discard")],
    );
    assert_eq!(text(&e), "draft");
    for (id, expected) in [(a, "lpha\n"), (b, "eta\n"), (c, "amma\n"), (d, "elta\n")] {
        assert_eq!(e.doc(id).buf().text(), expected);
    }
    e.feed_text(":qa!<cr>");
    assert!(e.should_quit());
}

#[test]
fn readonly_quit_never_promises_a_write_or_suggests_forcing_one() {
    let (mut e, [a, _, _]) = three_buffers();
    e.feed_text("x:view<cr>:q<cr>");
    assert_warning(
        &e,
        "a.txt has unsaved changes.",
        &[(":set noro", "allow writing"), (":q!", "discard")],
    );
    assert!(e.buf().readonly);
    e.feed_text(":set noro<cr>");
    assert!(!e.buf().readonly);
    e.set_readonly(strop_core::ReadonlyReason::Filesystem);
    e.feed_text(":q<cr>");
    assert_warning(
        &e,
        "a.txt has unsaved changes.",
        &[(":explain", "why readonly"), (":q!", "discard")],
    );
    e.feed_text(":b 2<cr>:qa<cr>");
    assert_warning(
        &e,
        "a.txt has unsaved changes.",
        &[(":ls", "buffers"), (":qa!", "discard")],
    );
    assert_eq!(e.doc(a).buf().text(), "lpha\n");
}

#[test]
fn unnamed_quit_offers_a_name_before_discard() {
    let mut e = editor("one\n");
    e.feed_text("x:q<cr>");
    assert_warning(
        &e,
        "[scratch] has unsaved changes.",
        &[(":w NAME", "save as"), (":q!", "discard")],
    );
    assert_eq!(text(&e), "ne\n");
    e.feed_text("u");
    assert_eq!(text(&e), "one\n");
}

#[test]
fn folder_quit_offers_review_not_a_write_and_quit() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("old"), "content").unwrap();
    let mut e = Editor::new_in(Buffer::from_text(""), root.path().to_owned());
    e.open_fixture(root.path()).unwrap();
    e.feed_text("ccnew<esc>:q<cr>");
    let message = format!("{} has unsaved changes.", root.path().display());
    assert_warning(
        &e,
        &message,
        &[(":w", "review changes"), (":q!", "discard")],
    );
    e.feed_text(":qa<cr>");
    assert_warning(&e, &message, &[(":ls", "buffers"), (":qa!", "discard")]);
    assert_eq!(text(&e), "new\n");
    assert_eq!(
        std::fs::read_to_string(root.path().join("old")).unwrap(),
        "content"
    );
}

#[test]
fn reg_lists_type_name_and_content() {
    let mut e = editor("one two\nthree\n");
    e.feed_text("yiw\"ayyjdd:pwd<cr>");
    assert_eq!(
        register_listing(&e, ""),
        concat!(
            "Type Name Content\n",
            "  l  \"\"   three^J\n",
            "  c  \"0   one\n",
            "  l  \"1   three^J\n",
            "  l  \"a   one two^J\n",
            // a plain yank is a copy: the clipboard registers hold it too
            "  c  \"*   one\n",
            "  c  \"+   one\n",
            "  c  \":   pwd\n",
        )
    );
    assert_eq!(
        register_listing(&e, "a0"),
        "Type Name Content\n  c  \"0   one\n  l  \"a   one two^J\n"
    );
    e.feed_text(":reg a<cr>");
    assert!(e.buf().readonly);
    assert_eq!(e.buf().name.as_deref(), Some("registers"));
    assert_eq!(text(&e), "Type Name Content\n  l  \"a   one two^J\n");
}

#[test]
fn marks_lists_mark_line_column_and_text_or_file() {
    let (mut e, [_, b, _]) = three_buffers();
    e.fixture_insert(0, "  indented\n");
    e.feed_text("ggllgmajV<esc>");
    e.editing.places.marks.insert('B', (b, 2));
    assert_eq!(
        mark_listing(&e),
        concat!(
            "mark line  col file/text\n",
            " a      1    2 indented\n",
            " B      1    2 b.txt\n",
            " <      2    2 alpha\n",
            " >      2    2 alpha\n",
        )
    );
    e.feed_text(":marks<cr>");
    assert_eq!(e.buf().name.as_deref(), Some("marks"));
}

/// Three files on disk, all open; the second and third modified.
fn on_disk() -> (tempfile::TempDir, Editor) {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(dir.path().join(name), "text\n").unwrap();
    }
    let mut e = Editor::new_in(Buffer::from_text(""), dir.path().to_owned());
    for name in ["a.txt", "b.txt", "c.txt"] {
        e.open_fixture(&dir.path().join(name)).unwrap();
        if name != "a.txt" {
            e.feed_text("x");
        }
    }
    (dir, e)
}

#[test]
fn wa_writes_every_modified_file_and_says_how_many() {
    let (dir, mut e) = on_disk();
    e.feed_text(":wa<cr>");
    assert_eq!(e.message(), "2 buffers written");
    e.wait_io().unwrap();
    for name in ["b.txt", "c.txt"] {
        assert_eq!(
            std::fs::read_to_string(dir.path().join(name)).unwrap(),
            "ext\n"
        );
    }
    assert!(!e.any_dirty());
}

#[test]
fn wa_reports_a_modified_buffer_that_has_no_name() {
    let (dir, mut e) = on_disk();
    e.feed_text(":enew<cr>iunnamed<esc>");
    e.feed_text(":wa<cr>");
    assert_eq!(
        e.message(),
        "2 buffers written; 1 modified buffer without a file name not written (:w NAME)"
    );
    e.wait_io().unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
        "ext\n"
    );
    assert!(e.any_dirty(), "the unnamed text is still there");
}

#[test]
fn wqa_quits_once_the_writes_have_landed() {
    let (dir, mut e) = on_disk();
    e.feed_text(":wqa<cr>");
    assert!(!e.should_quit(), "not before the files are written");
    e.wait_io().unwrap();
    assert!(e.should_quit());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("c.txt")).unwrap(),
        "ext\n"
    );
}

#[test]
fn wqa_stays_open_when_an_unnamed_buffer_would_be_lost() {
    let (_dir, mut e) = on_disk();
    e.feed_text(":enew<cr>iunnamed<esc>:xa<cr>");
    assert!(e.message().contains("without a file name"));
    e.wait_io().unwrap();
    assert!(!e.should_quit());
}

#[test]
fn x_and_up_write_only_a_modified_buffer() {
    let (dir, mut e) = on_disk();
    let path = dir.path().join("c.txt");
    // unmodified: nothing is written, the stamp on disk is not touched
    e.feed_text(":b a.txt<cr>:up<cr>");
    assert!(!e.io_pending());
    e.feed_text(":b c.txt<cr>:up<cr>");
    e.wait_io().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "ext\n");
    assert!(e.world.docs.len() > 1, ":up does not close");
    let before = e.world.docs.len();
    e.feed_text(":x<cr>");
    e.wait_io().unwrap();
    assert_eq!(
        e.world.docs.len(),
        before - 1,
        ":x on a clean buffer closes it"
    );
}

#[test]
fn new_buffers_and_window_commands() {
    let (mut e, [a, _, _]) = three_buffers();
    e.feed_text(":vnew<cr>");
    assert_eq!(e.world.windows.panes.len(), 2);
    assert_ne!(e.current(), a);
    e.feed_text(":b 1<cr>:only<cr>");
    assert_eq!(e.world.windows.panes.len(), 1);
    assert_eq!(e.current(), a);
    e.feed_text(":close<cr>");
    assert_eq!(e.message(), "cannot close the last window");
}
