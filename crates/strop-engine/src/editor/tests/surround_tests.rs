//! Surround behind the match prefix (pending-key cards RFC §1, #363):
//! `md` `mr` `ms` `mss`, Visual `ms`; the old spellings are gone.

use super::*;

fn text(e: &Editor) -> String {
    e.buf().text().to_string()
}

#[test]
fn md_deletes_pair() {
    let mut e = Editor::new(Buffer::from_text("say \"hi\" now\n"));
    e.feed_text("w"); // onto "hi"
    e.feed_text("md\"");
    assert_eq!(text(&e), "say hi now\n");
    // and undo restores the pair as one unit
    e.feed_text("u");
    assert_eq!(text(&e), "say \"hi\" now\n");
}

#[test]
fn mr_replaces_pair() {
    let mut e = Editor::new(Buffer::from_text("call(a, b)\n"));
    e.feed_text("f("); // onto the open paren (on-pair counts as inside)
    e.feed_text("mr(["); // change (…) to […]
    assert_eq!(text(&e), "call[a, b]\n");
    e.feed_text("u");
    assert_eq!(text(&e), "call(a, b)\n");
}

#[test]
fn ms_wraps_a_motion() {
    let mut e = Editor::new(Buffer::from_text("make it sharp\n"));
    e.feed_text("w"); // onto "it"
    e.feed_text("msiw\"");
    assert_eq!(text(&e), "make \"it\" sharp\n");
    e.feed_text("u");
    assert_eq!(text(&e), "make it sharp\n");
}

#[test]
fn mss_wraps_the_line_without_its_indent() {
    let mut e = Editor::new(Buffer::from_text("    wrap me\nnext\n"));
    e.feed_text("mss(");
    assert_eq!(text(&e), "    (wrap me)\nnext\n");
}

#[test]
fn visual_ms_wraps_selection() {
    let mut e = Editor::new(Buffer::from_text("wrap me up\n"));
    e.feed_text("ve"); // select "wrap"
    e.feed_text("ms(");
    assert_eq!(text(&e), "(wrap) me up\n");
}

/// #342: every key the pair table names wraps, replaces and deletes with
/// the pair the table names (`ysiw{` once wrote `{it{`).
#[test]
fn every_pair_key_uses_the_pair_the_table_names() {
    for row in strop_grammar::PAIRS {
        for key in row.keys.chars() {
            let (open, close) = (row.open, row.close);
            let mut e = Editor::new(Buffer::from_text("make it sharp\n"));
            e.feed_text(&format!("wmsiw{key}"));
            assert_eq!(
                text(&e),
                format!("make {open}it{close} sharp\n"),
                "msiw{key}"
            );
            let mut e = Editor::new(Buffer::from_text("say \"hi\" now\n"));
            e.feed_text(&format!("wmr\"{key}"));
            assert_eq!(text(&e), format!("say {open}hi{close} now\n"), "mr\"{key}");
            e.feed_text(&format!("md{key}"));
            assert_eq!(text(&e), "say hi now\n", "md{key}");
        }
    }
}

/// The old surround spellings are not commands any more: `ds` `cs` `ys`
/// are Vim's nothing (`s` is no motion), refused at the `s`.
#[test]
fn the_old_spellings_are_refused() {
    for keys in ["ds", "cs", "ys"] {
        let mut e = Editor::new(Buffer::from_text("say \"hi\" now\n"));
        e.feed_text("w");
        e.feed_text(keys);
        assert_eq!(text(&e), "say \"hi\" now\n", "{keys}");
        assert_eq!(e.message, format!("not an editor command: {keys}"));
    }
}

/// Visual `S` is Vim's again: change the selected lines.
#[test]
fn visual_s_changes_the_selected_lines() {
    let mut e = Editor::new(Buffer::from_text("one\ntwo\nthree\n"));
    e.feed_text("vjSnew<esc>");
    assert_eq!(text(&e), "new\nthree\n");
}

/// Marks are set with `gm`; `'` and `` ` `` jump as before, and a jump to
/// an unset mark names the key that sets it.
#[test]
fn gm_sets_a_mark_and_quote_jumps_to_it() {
    let mut e = Editor::new(Buffer::from_text("one\n  two\nthree\n"));
    e.feed_text("jgmaG'a");
    assert_eq!(e.head(), 6, "the first non-blank of line 2");
    e.feed_text("'b");
    assert_eq!(e.message, "mark b not set (gmb sets it)");
    // Visual sets a mark too
    e.feed_text("G0vgmb<esc>gg`b");
    assert_eq!(e.head(), 10);
}

/// `mm` jumps to the matching bracket, as `%` does.
#[test]
fn mm_is_the_matching_bracket() {
    let mut e = Editor::new(Buffer::from_text("fn f(x) { y }\n"));
    e.feed_text("f(mm");
    assert_eq!(e.head(), 6);
    e.feed_text("mm");
    assert_eq!(e.head(), 4);
}

/// `mi` / `ma` select an object: Visual with the object, as `vi` / `va`.
#[test]
fn mi_and_ma_select_an_object() {
    let mut e = Editor::new(Buffer::from_text("call(a, b) x\n"));
    e.feed_text("fami(");
    assert_eq!(e.mode, crate::editor::Mode::Visual);
    e.feed_text("d");
    assert_eq!(text(&e), "call() x\n");
    let mut e = Editor::new(Buffer::from_text("call(a, b) x\n"));
    e.feed_text("fama(d");
    assert_eq!(text(&e), "call x\n");
    // in Visual, `mi` is `i`
    let mut e = Editor::new(Buffer::from_text("call(a, b) x\n"));
    e.feed_text("favmi(d");
    assert_eq!(text(&e), "call() x\n");
}

/// `.` repeats `ms`, `mr` and `md`.
#[test]
fn dot_repeats_the_surround_forms() {
    let mut e = Editor::new(Buffer::from_text("one two\n"));
    e.feed_text("msiw(W.");
    assert_eq!(text(&e), "(one) (two)\n");
    e.feed_text("0mr([W.");
    assert_eq!(text(&e), "[one] [two]\n");
    e.feed_text("0md[W.");
    assert_eq!(text(&e), "one two\n");
}

/// A recorded macro with `gm` replays.
#[test]
fn a_macro_with_gm_replays() {
    let mut e = Editor::new(Buffer::from_text("a\nb\nc\nd\n"));
    e.feed_text("qqgmajq");
    e.feed_text("@q'a");
    assert_eq!(
        e.buf().line_of(e.head()),
        1,
        "the replay set mark a on line 2"
    );
}

/// A character that can never be a pair is refused at once, not left
/// pending (`ysiwt` once waited for Esc).
#[test]
fn a_key_that_is_no_pair_is_refused_at_once() {
    for keys in ["msiwx", "md5", "mr(x"] {
        let mut e = Editor::new(Buffer::from_text("(make) it\n"));
        e.feed_text(keys);
        assert!(e.walker().is_ground(), "{keys} left the walker pending");
        assert_eq!(text(&e), "(make) it\n", "{keys}");
    }
}
