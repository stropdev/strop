use super::*;
use crate::{parse, resolve, select_object, Parse};

fn cmd(keys: &str) -> crate::Command {
    match parse(keys) {
        Parse::Complete(c) => c,
        other => panic!("{keys} parsed as {other:?}"),
    }
}

fn boundaries(text: &str) -> impl Iterator<Item = usize> + '_ {
    (0..text.len()).filter(|&at| text.is_char_boundary(at))
}

/// The range `keys` operates on from every offset: `start..end`, or `-`.
fn covers(text: &str, keys: &str) -> String {
    let buf = Buffer::from_text(text);
    let command = cmd(keys);
    boundaries(text)
        .map(|at| match resolve(&buf, at, &command).unwrap() {
            Some(r) => format!("{}..{}", r.range.start.get(), r.range.end.get()),
            None => "-".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The Visual selection `keys` makes with the anchor at `anchor` and the head at each
/// offset: `anchor..head` (`L` when linewise), or `-`.
fn extends(text: &str, anchor: usize, keys: &str) -> String {
    let buf = Buffer::from_text(text);
    let command = cmd(keys);
    boundaries(text)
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

const WORDS: &str = "foo bar_baz  qux.quux (a)\tz\n  indent  w\n";
const BLOCKS: &str = "f(a, (b), c) { x\n    y {z}\n  }\n[1, [2]] <a <b>> end\n";
const QUOTES: &str = "say \"a b\"  and 'c' `d` \"it's\"  \\\"x\\\" \"open\n";
const NEST: &str = "a (b [c {d} e] (f)) g (h) <i> \"q\"\n(x\n(y)\n) [)] ((\n";
const TAGS: &str = "<a><b>x</b> <i/> <c d=\"1\">yy</c></a> <p></p>\n<x>\n  <y>z</y>\n</x> <q>\n";

/// Every object key from every offset, frozen after reading samples against Vim
/// (`UPDATE_GOLDEN=1` rewrites `golden.txt`).
#[test]
fn objects_from_every_offset_match_the_golden_table() {
    let mut out = String::new();
    let mut put =
        |name: &str, keys: &str, line: String| out.push_str(&format!("{name}|{keys}|{line}\n"));
    for keys in [
        "yiw", "yaw", "yiW", "yaW", "y2iw", "y2aw", "y3iw", "y2iW", "y2aW",
    ] {
        put("WORDS", keys, covers(WORDS, keys));
    }
    for keys in [
        "yi(", "ya(", "yi{", "ya{", "yi[", "ya[", "yi<", "ya<", "y2i(", "y2a(", "y2i{", "y3i(",
        "yib", "yaB", "y2i<",
    ] {
        put("BLOCKS", keys, covers(BLOCKS, keys));
    }
    for keys in ["yi\"", "ya\"", "yi'", "ya'", "yi`", "ya`", "y2i\"", "y2a\""] {
        put("QUOTES", keys, covers(QUOTES, keys));
    }
    for keys in ["yit", "yat", "y2it", "y2at", "y3it"] {
        put("TAGS", keys, covers(TAGS, keys));
    }
    for keys in [
        "mdb", "md(", "md)", "md[", "md]", "md{", "md}", "md<", "md>", "md\"", "mdm", "2md(",
        "3md(", "2mdb", "2mdm", "3mdm", "4mdm", "yim", "yam", "y2im", "y2am", "y3im", "mr(b",
        "2mr(b",
    ] {
        put("NEST", keys, covers(NEST, keys));
    }
    for (name, text, anchor, keys) in [
        ("WORDS", WORDS, 0usize, vec!["iw", "aw", "iW", "aW", "2iw"]),
        ("WORDS", WORDS, 8, vec!["iw", "aw", "iW"]),
        (
            "BLOCKS",
            BLOCKS,
            2,
            vec!["i(", "a(", "i{", "a{", "i[", "a<"],
        ),
        ("BLOCKS", BLOCKS, 20, vec!["i{", "a{", "2i{"]),
        ("QUOTES", QUOTES, 5, vec!["i\"", "a\""]),
        ("TAGS", TAGS, 3, vec!["it", "at"]),
    ]
    .iter()
    .flat_map(|(n, t, a, ks)| ks.iter().map(move |k| (*n, *t, *a, *k)))
    {
        put(
            &format!("{name}@{anchor}"),
            &format!("v{keys}"),
            extends(text, anchor, keys),
        );
    }
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/resolve/objects/golden.txt"
            ),
            &out,
        )
        .unwrap();
    }
    let golden: String = include_str!("golden.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| format!("{l}\n"))
        .collect();
    for (got, want) in out.lines().zip(golden.lines()) {
        assert_eq!(got, want);
    }
    assert_eq!(out, golden);
}

const ENDS: &str = "alpha beta\ngamma  \n\n  delta\nx y z";

/// Word objects around line ends, blank lines and the buffer's end, with
/// counts and Visual extensions in both directions (`UPDATE_GOLDEN=1`
/// rewrites `golden_ends.txt`).
#[test]
fn word_objects_at_line_ends_match_the_golden_table() {
    let mut out = String::new();
    for keys in [
        "yiw", "yaw", "yiW", "yaW", "y2iw", "y2aw", "y3aw", "y3iw", "y4aw", "y2aW", "y3iW", "y5aw",
    ] {
        out.push_str(&format!("ENDS|{keys}|{}\n", covers(ENDS, keys)));
    }
    for anchor in [0usize, 8, 14, 20, 27, 30] {
        for keys in ["iw", "aw", "iW", "aW", "2iw", "2aw", "3aw"] {
            out.push_str(&format!(
                "ENDS@{anchor}|v{keys}|{}\n",
                extends(ENDS, anchor, keys)
            ));
        }
    }
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/resolve/objects/golden_ends.txt"
            ),
            &out,
        )
        .unwrap();
    }
    assert_eq!(out, include_str!("golden_ends.txt"));
}

/// Vim 9.1 and Neovim: with the cursor on the closing quote of the first pair,
/// `yi"` takes that pair's contents (stropdev/strop#676).
#[test]
fn quote_object_on_a_closing_quote_takes_its_own_pair() {
    let text = "say \"a b\"  and \"c\" end\n";
    let buf = Buffer::from_text(text);
    let r = resolve(&buf, 8, &cmd("yi\"")).unwrap().unwrap();
    assert_eq!(&text[r.range.start.get()..r.range.end.get()], "a b");
}
