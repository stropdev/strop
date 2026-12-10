use crate::{parse, resolve, Parse};
use strop_core::Buffer;

fn covers(text: &str, keys: &str) -> String {
    let buf = Buffer::from_text(text);
    let Parse::Complete(command) = parse(keys) else {
        panic!("{keys}")
    };
    (0..text.len())
        .filter(|&at| text.is_char_boundary(at))
        .map(|at| match resolve(&buf, at, &command).unwrap() {
            Some(r) => format!("{}..{}", r.range.start.get(), r.range.end.get()),
            None => "-".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

const TEXTS: &[(&str, &str)] = &[
    ("nested", "<a><b>x</b> <i/> <c d=\"1\">yy</c></a> <p></p>\n"),
    ("same", "<d><d>1</d><d>2</d></d><d>3</d>\n"),
    ("lines", "<x>\n  <y>z</y>\n</x> <q>\n"),
    (
        "odd",
        "<!-- c --><br><a href=x>l</a> <> </> <a\tb>t</a>\r\n<E>u</E> <e>v</e>\n",
    ),
    ("close", "</a> <b>x</b></c> <d>y\n"),
    (
        "names",
        "<a-b>1</a-b><ab>2</ab><a>3</a> <a >4</a > <a/>5</a>\n",
    ),
    ("tight", "<a>x</a><b></b><c>\n"),
    ("angle", "1 < 2 <p x=\"a>b\">q</p> a<b>c\n"),
];

const KEYS: &[&str] = &["yit", "yat", "y2it", "y2at", "y3it"];

/// `it`/`at` from every offset of every text, frozen after reading samples
/// against Vim (`UPDATE_GOLDEN=1` rewrites `golden.txt`).
#[test]
fn tag_objects_from_every_offset_match_the_golden_table() {
    let mut out = String::new();
    for (name, text) in TEXTS {
        for keys in KEYS {
            out.push_str(&format!("{name}|{keys}|{}\n", covers(text, keys)));
        }
    }
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(
            concat!(env!("CARGO_MANIFEST_DIR"), "/src/resolve/tags/golden.txt"),
            &out,
        )
        .unwrap();
    }
    let golden = include_str!("golden.txt");
    for (got, want) in out.lines().zip(golden.lines()) {
        assert_eq!(got, want);
    }
    assert_eq!(out, golden);
}

/// stropdev/strop#701, checked against Neovim: the inner text keeps its line
/// breaks at both ends, and a cursor in a line's indent takes the tag after
/// the indent.
#[test]
fn inner_keeps_line_breaks_and_the_indent_is_skipped() {
    let text = "<x>\n  <y>z</y>\n</x>\n";
    let covers_at = |keys: &str, at: usize| {
        let buf = Buffer::from_text(text);
        let Parse::Complete(command) = parse(keys) else {
            panic!("{keys}")
        };
        let r = resolve(&buf, at, &command).unwrap().unwrap();
        (r.range.start.get(), r.range.end.get())
    };
    assert_eq!(covers_at("yit", 1), (3, 15));
    assert_eq!(covers_at("y2it", 8), (3, 15));
    assert_eq!(covers_at("yit", 4), (9, 10));
    assert_eq!(covers_at("yat", 4), (6, 14));
}

/// The indent is skipped up to its end and no further, and a line of nothing
/// but indent has nothing after it to select.
#[test]
fn the_indent_is_skipped_exactly_to_its_end() {
    let text = "<x>\n  <y>z</y>\n \t\n</x>\n";
    let at = |keys: &str, offset: usize| {
        let buf = Buffer::from_text(text);
        let Parse::Complete(command) = parse(keys) else {
            panic!("{keys}")
        };
        resolve(&buf, offset, &command)
            .unwrap()
            .map(|r| (r.range.start.get(), r.range.end.get()))
    };
    // offsets 4 and 5 are the two spaces, 6 the `<` of `<y>`
    assert_eq!(at("yat", 4), Some((6, 14)));
    assert_eq!(at("yat", 5), Some((6, 14)));
    assert_eq!(at("yat", 6), Some((6, 14)));
    // one before the indent (the line break of line 1) is the outer element
    assert_eq!(at("yat", 3), Some((0, 22)));
    // an indent-only line (offsets 15..17) belongs to the outer element
    assert_eq!(at("yit", 15), Some((3, 18)));
    assert_eq!(at("yit", 16), Some((3, 18)));
    assert_eq!(at("yit", 17), Some((3, 18)));
}
