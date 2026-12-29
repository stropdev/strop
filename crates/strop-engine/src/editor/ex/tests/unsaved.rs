//! A named edit is a switch, even when admission needs to read first.
use super::{Buffer, Editor};
use std::fs;

const FIRST: &str = "first\nsecond  \nthird\n";
const EDITED: &str = "first\n!second  \nthird\n";
const OTHER: &str = "other\nlast";

fn setup() -> (tempfile::TempDir, Editor) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("one.txt"), FIRST).unwrap();
    fs::write(dir.path().join("two + more.txt"), OTHER).unwrap();
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.path().to_owned());
    editor.open_fixture(&dir.path().join("one.txt")).unwrap();
    editor.feed_text("jI!<esc>");
    assert_eq!(editor.buf().text(), EDITED);
    (dir, editor)
}

fn command(editor: &mut Editor, keys: &str) {
    editor.feed_text(keys);
    editor.wait_io().unwrap();
}

#[test]
fn switching_between_two_changed_files_preserves_both_histories_and_places() {
    let (dir, mut e) = setup();
    let first = e.current();
    let place = e.head();
    let revision = e.buf().revision();
    command(&mut e, ":e +2 two + more.txt<cr>");
    let second = e.current();
    assert_ne!(first, second);
    assert_eq!(e.head(), "other\n".len());
    command(&mut e, "I#<esc>:e one.txt<cr>");
    assert_eq!(
        (e.current(), e.head(), e.buf().revision()),
        (first, place, revision)
    );
    assert_eq!(e.buf().text(), EDITED);
    assert_eq!(e.doc(second).buf().text(), "other\n#last");
    assert!(e.doc(second).buf().is_dirty() && e.buf().is_dirty());
    command(&mut e, "u<c-^>");
    assert_eq!(e.current(), second);
    assert_eq!(e.buf().text(), "other\n#last");
    command(&mut e, "u");
    assert_eq!(e.doc(first).buf().text(), FIRST);
    assert_eq!(e.doc(second).buf().text(), OTHER);
    assert_eq!(
        fs::read_to_string(dir.path().join("one.txt")).unwrap(),
        FIRST
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("two + more.txt")).unwrap(),
        OTHER
    );
}

#[test]
fn same_path_and_failed_switch_keep_text_but_explicit_reload_discards() {
    let (dir, mut e) = setup();
    let id = e.current();
    fs::write(dir.path().join("invalid"), [0xff]).unwrap();
    command(&mut e, ":e one.txt<cr>");
    assert_eq!(e.current(), id);
    assert_eq!(e.buf().text(), EDITED);
    command(&mut e, ":e invalid<cr>");
    assert!(!e.message().is_empty());
    assert_eq!(e.current(), id);
    assert_eq!(e.buf().text(), EDITED);
    command(&mut e, ":e<cr>");
    assert!(e.message().contains("unsaved changes"));
    assert_eq!(e.buf().text(), EDITED);
    command(&mut e, ":e!<cr>");
    assert_eq!(e.current(), id);
    assert_eq!(e.buf().text(), FIRST);
    assert!(!e.buf().is_dirty());
}

#[cfg(unix)]
#[test]
fn canonical_alias_admission_finds_the_dirty_original_even_when_hidden() {
    let (dir, mut e) = setup();
    std::os::unix::fs::symlink("one.txt", dir.path().join("alias")).unwrap();
    let original = e.current();
    command(&mut e, ":e alias<cr>");
    assert_eq!(e.current(), original);
    assert_eq!(e.buf().text(), EDITED);
    command(&mut e, ":view<cr>:e two + more.txt<cr>");
    let other = e.current();
    assert_ne!(original, other);
    command(&mut e, "I+<esc>:e alias<cr>");
    assert_eq!(e.current(), original);
    assert!(e.buf().readonly && e.buf().is_dirty());
    assert_eq!(e.buf().text(), EDITED);
    assert_eq!(e.doc(other).buf().text(), "+other\nlast");
    assert_eq!(e.world.docs.len(), 2);
}
