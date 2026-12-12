//! Edit-family contracts (lifted from strop-engine's editor/tests/edit_tests.rs):
//! the clipboard write, linewise registers, `:noh`, `:wq` on a failed save,
//! `:e`/`:q`, and the edges of the last line and of combining marks.
use crate::support::Drive;
use strop_engine::editor::Editor;

fn file(dir: &tempfile::TempDir, name: &str, text: &str) -> std::path::PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn a_plus_register_yank_asks_the_host_to_copy() {
    let mut d = Drive::new("hello world\n");
    d.keys("\"+yw");
    assert_eq!(d.clipboard.as_deref(), Some("hello "));
    assert_eq!(d.observe().register, "hello ");
    let mut d = Drive::new("hello world\n");
    d.keys("vl\"+y");
    assert_eq!(d.clipboard.as_deref(), Some("he"));
}

#[test]
fn visual_line_delete_takes_whole_lines_and_puts_them_back_linewise() {
    let mut d = Drive::new("a\nb\nc\nd\n");
    d.keys("Vjd");
    assert_eq!(d.text(), "c\nd\n");
    d.keys("P");
    assert_eq!(d.text(), "a\nb\nc\nd\n");
}

#[test]
fn wq_never_closes_a_failed_save() {
    // 0014 P0: a disk error or external change must keep the buffer
    // open and dirty — closing would be silent data loss.
    let dir = tempfile::tempdir().unwrap();
    let f = file(&dir, "wq.txt", "one\n");
    let mut d = Drive::of(Editor::new(
        strop_engine::editor::test_support::open_buffer(&f).unwrap(),
    ));
    d.keys("ix<esc>");
    std::fs::write(&f, "external\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&f)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(123))
        .unwrap();
    d.keys(":wq<cr>");
    assert!(!d.quit, "failed save must not close");
    assert!(d.observe().dirty, "still dirty");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "external\n");
    d.keys(":wq!<cr>");
    assert!(d.quit, "forced write quits");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "xone\n");
}

#[test]
fn ex_open_and_close_buffers() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(&dir, "second.txt", "second\n");
    let mut d = Drive::new("first\n");
    d.keys(&format!(":e {}<cr>", path.display()));
    assert_eq!(d.text(), "second\n");
    d.keys(":q<cr>");
    assert_eq!(d.text(), "first\n");
    assert!(!d.quit, "closing the second buffer leaves the first");
    // a dirty buffer refuses :q and allows :q!
    d.keys("ix<esc>");
    d.keys(":q<cr>");
    assert!(!d.quit);
    assert!(d.message().contains("unsaved"));
    d.keys(":q!<cr>");
    assert!(d.quit);
}

/// #706: emptying an unterminated last line leaves it as an empty line, as
/// Neovim does; the break before it is not taken.
#[test]
fn emptying_an_unterminated_last_line_keeps_it() {
    for keys in ["2G0d$", "2G0d}", "2G0dg_", "2G$dv0"] {
        let mut d = Drive::new("short\nno newline");
        d.keys(keys);
        assert_eq!(d.text(), "short\n\n", "{keys}");
    }
    // not a last line, and not emptied: unchanged behaviour
    let mut d = Drive::new("short\nno newline");
    d.keys("2G$dw");
    assert_eq!(d.text(), "short\nno newlin");
    let mut d = Drive::new("short");
    d.keys("d$");
    assert_eq!(d.text(), "");
}

/// #684: a base character with its combining mark is one cell; the cursor
/// never rests on the mark.
#[test]
fn the_cursor_rests_on_the_base_of_a_combined_character() {
    let mut d = Drive::new("e\u{301}x y\n");
    d.keys("$d0");
    assert_eq!(d.text(), "y\n");
    let mut d = Drive::new("e\u{301}x y\n");
    d.keys("2|d$");
    assert_eq!(d.text(), "e\u{301}\n");
    assert_eq!(d.cursor(), 0);
    let mut d = Drive::new("e\u{301}x y\n");
    d.keys("dl");
    assert_eq!(d.text(), "x y\n");
}

#[test]
fn the_cluster_is_one_cell_for_normal_mode_and_insert_may_split_it() {
    let mut d = Drive::new("e\u{301}x\n");
    d.keys("l");
    assert_eq!(d.cursor(), 3, "normal mode steps over the whole cluster");
    d.keys("0i<right>");
    assert_eq!(d.cursor(), 1, "insert mode may rest between base and mark");
}
