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
