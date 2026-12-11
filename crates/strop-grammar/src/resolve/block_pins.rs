//! Paragraph, sentence, bracket and quote scans over texts with the awkward
//! edges (blank and white lines, the buffer's ends, escapes, unmatched
//! marks), frozen after comparing every operator range with Neovim's yank
//! (`UPDATE_GOLDEN=1` rewrites `block_pins.txt`). The `im`/`am` rows and the
//! Visual rows are strop's own and are frozen as they are.

use crate::{parse, resolve, select_object, Parse};
use strop_core::Buffer;

const PARA: &str = "one two.  Three\nfour?  Five!\n\n  \nsecond para\n  has lines.\n\n\nlast one";
const EDGES: &str = "\n\na\n\n\n\nb\n";
const BRACKETS: &str = "(a [b] {c}) (w\n  v)\n[1 (2\n] <p <q>> )\n";
const MATCHES: &str = "f(a, \"b)c\", 'x', '\\'', ')', \"d\\\"(\") + [\n  (1 \"x\" 2)\n] {x \"unclosed ( }\n<(> '(' ) \\(\n";
const QUOTES: &str = "a \"b\" 'c' `d` \"e f\" \"unterminated\n\"x\"\"y\" 'it''s' \"a b\"  z\n";

fn command(keys: &str) -> crate::Command {
    match parse(keys) {
        Parse::Complete(c) => c,
        other => panic!("{keys}: {other:?}"),
    }
}

fn covers(text: &str, keys: &str) -> String {
    let buf = Buffer::from_text(text);
    let command = command(keys);
    (0..text.len())
        .filter(|&at| text.is_char_boundary(at))
        .map(|at| match resolve(&buf, at, &command).unwrap() {
            Some(r) => format!("{}..{}", r.range.start.get(), r.range.end.get()),
            None => "-".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn moves(text: &str, keys: &str) -> String {
    let buf = Buffer::from_text(text);
    let command = command(keys);
    (0..text.len())
        .filter(|&at| text.is_char_boundary(at))
        .map(|at| {
            match resolve(&buf, at, &command)
                .unwrap()
                .and_then(|r| r.motion_target)
            {
                Some(to) => to.to_string(),
                None => "-".into(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn extends(text: &str, anchor: usize, keys: &str) -> String {
    let buf = Buffer::from_text(text);
    let command = command(keys);
    (0..text.len())
        .filter(|&at| text.is_char_boundary(at))
        .map(|head| match select_object(&buf, anchor, head, &command) {
            Some(s) => format!(
                "{}..{}{}",
                s.anchor,
                s.head,
                if s.linewise { "L" } else { "" }
            ),
            None => "-".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn scans_over_awkward_texts_match_the_golden_table() {
    let mut out = String::new();
    for keys in [
        "y(", "y)", "y2(", "y2)", "y3)", "y{", "y}", "y2}", "y3{", "yip", "yap", "y2ip", "y2ap",
        "y3ip", "y3ap", "y4ip",
    ] {
        out.push_str(&format!("PARA|{keys}|{}\n", covers(PARA, keys)));
        out.push_str(&format!("EDGES|{keys}|{}\n", covers(EDGES, keys)));
    }
    for keys in [
        "y[(", "y[{", "y])", "y]}", "y2[(", "y2])", "yi(", "ya(", "yib", "y2i(", "y2a(", "yi[",
        "ya[", "yi{", "ya{", "yi<", "ya<", "y2i<", "y3i(",
    ] {
        out.push_str(&format!("BRACKETS|{keys}|{}\n", covers(BRACKETS, keys)));
    }
    for keys in [
        "yi\"", "ya\"", "yi'", "ya'", "yi`", "ya`", "y2i\"", "y2a\"", "y3i\"", "y2i'",
    ] {
        out.push_str(&format!("QUOTES|{keys}|{}\n", covers(QUOTES, keys)));
    }
    out.push_str(&format!("MATCHES|%|{}\n", moves(MATCHES, "%")));
    out.push_str(&format!("MATCHES|y%|{}\n", covers(MATCHES, "y%")));
    for keys in ["yim", "yam", "y2im", "y2am", "y3im"] {
        out.push_str(&format!("BRACKETS|{keys}|{}\n", covers(BRACKETS, keys)));
    }
    for (name, text, anchors) in [
        ("PARA", PARA, vec![0usize, 20, 33, 50]),
        ("EDGES", EDGES, vec![0, 2, 6]),
    ] {
        for anchor in anchors {
            for keys in ["ip", "ap", "2ip", "2ap", "3ap"] {
                out.push_str(&format!(
                    "{name}@{anchor}|v{keys}|{}\n",
                    extends(text, anchor, keys)
                ));
            }
        }
    }
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(
            concat!(env!("CARGO_MANIFEST_DIR"), "/src/resolve/block_pins.txt"),
            &out,
        )
        .unwrap();
    }
    assert_eq!(out, include_str!("block_pins.txt"));
}

fn target(text: &str, at: usize, keys: &str) -> Option<(usize, usize, Option<usize>)> {
    let buf = Buffer::from_text(text);
    resolve(&buf, at, &command(keys))
        .unwrap()
        .map(|r| (r.range.start.get(), r.range.end.get(), r.motion_target))
}

#[test]
fn small_scans_that_the_tables_missed() {
    // an around-quote object of an empty pair takes the blank after it
    assert_eq!(target("\"\" ", 0, "ya\"").map(|t| (t.0, t.1)), Some((0, 3)));
    // an empty second-level block is empty, not absent
    assert_eq!(target(" (()", 0, "y2i(").map(|t| (t.0, t.1)), Some((3, 3)));
    // `%` from a quote does not pair a bracket inside its string with the one outside
    assert_eq!(target("\"(\")", 0, "y%"), None);
    // a bracket in a character literal pairs as if it stood outside it
    assert_eq!(target("'(')'", 0, "y%"), Some((0, 4, Some(3))));
    // from a quote on a later line, the bracket before it pairs with the one after
    assert_eq!(target("(\n\"\")", 2, "y%"), Some((0, 3, Some(0))));
    // nesting counts both ways
    assert_eq!(target("(()", 0, "y%"), None);
    assert_eq!(target("(())", 0, "y%"), Some((0, 4, Some(3))));
}
