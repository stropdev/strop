//! Indent detection RFC: the sampler on the kernel's rule. The fixtures are
//! the cause table's files, one per cause; the generated trees are block
//! structure printed at one width with the lines that blinded the old
//! lexer scattered through them.

use super::*;

fn detect(text: &str) -> Verdict {
    detect_indent(&ropey::Rope::from_str(text)).verdict
}

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("../../../../fixtures/indent/", $name)),
        )
    };
}

/// Each file of the cause table, with what its lines alone show. Where the
/// table wants a language's answer (Markdown, an empty file, a shell
/// script whose blocks never step by one width), the content stays
/// `Unknown` or is not consulted, and the language row decides.
#[test]
fn every_cause_detects_from_its_lines() {
    let cases = [
        (fixture!("01-yaml-glob.yml"), Verdict::Spaces { width: 2 }),
        (fixture!("02-c-deref.c"), Verdict::Spaces { width: 2 }),
        (fixture!("03-py-rawstring.py"), Verdict::Spaces { width: 2 }),
        (fixture!("04-go-three-lines.go"), Verdict::Tabs),
        (fixture!("05-Makefile"), Verdict::Tabs),
        (
            fixture!("06-rust-quote-char.rs"),
            Verdict::Spaces { width: 2 },
        ),
        (fixture!("07-md-numbered.md"), Verdict::Spaces { width: 3 }),
        (
            fixture!("08-gnu-style.c"),
            Verdict::SpacesAndTabs { width: 2 },
        ),
        (fixture!("09-empty.yml"), Verdict::Unknown),
        (
            fixture!("10-lua-comment-quote.lua"),
            Verdict::Spaces { width: 2 },
        ),
        (fixture!("12-mixed-half.rs"), Verdict::Unknown),
        (fixture!("13-sh-glob.sh"), Verdict::Unknown),
        (fixture!("14-google-cpp.cc"), Verdict::Spaces { width: 2 }),
        (fixture!("15-vimscript.vim"), Verdict::Spaces { width: 2 }),
        (fixture!("16-py-tiny.py"), Verdict::Spaces { width: 4 }),
        (fixture!("17-json-tiny.json"), Verdict::Spaces { width: 2 }),
        (fixture!("18-lean-tiny.lean"), Verdict::Spaces { width: 2 }),
        (fixture!("19-leading-inline-comment.c"), Verdict::Tabs),
        (
            fixture!("20-rust-rawstring.rs"),
            Verdict::Spaces { width: 4 },
        ),
        (fixture!("21-py-one-stray.py"), Verdict::Spaces { width: 4 }),
        (fixture!("22-rs-one-stray.rs"), Verdict::Spaces { width: 4 }),
        (fixture!("23-py-stray-two.py"), Verdict::Spaces { width: 4 }),
    ];
    for ((name, text), wanted) in cases {
        assert_eq!(detect(text), wanted, "{name}");
    }
}

#[test]
fn a_block_comment_opening_a_line_is_skipped_through_its_close() {
    let text = "fn f() {\n    a;\n/*\n   prose\n   prose\n   prose\n*/\n    b;\n}\n";
    let leads = sample(&ropey::Rope::from_str(text));
    assert_eq!(
        leads.len(),
        5,
        "the opener counts, its body and closer do not"
    );
    assert_eq!(detect(text), Verdict::Spaces { width: 4 });
}

#[test]
fn blank_and_irregular_lines_are_not_evidence() {
    let leads = sample(&ropey::Rope::from_str("a\n  \n\n \tx\n\t y\n"));
    assert_eq!(
        leads,
        [Lead { tabs: 0, spaces: 0 }, Lead { tabs: 1, spaces: 1 }]
    );
}

#[test]
fn sampling_is_bounded_by_lines() {
    let mut text = String::from("fn f() {\n");
    for _ in 0..1000 {
        text.push_str("    a;\n");
    }
    for _ in 0..1500 {
        text.push_str("\tb;\n");
    }
    assert_eq!(detect(&text), Verdict::Spaces { width: 4 });
}

#[test]
fn sampling_is_bounded_by_bytes() {
    let mut text = String::from("fn f() {\n");
    let long = format!("    {}\n", "x".repeat(600));
    for _ in 0..600 {
        text.push_str(&long);
    }
    for _ in 0..500 {
        text.push_str("\tb;\n");
    }
    const { assert!(600 * 605 > SAMPLE_BYTES, "the fixture exceeds the budget") }
    assert_eq!(detect(&text), Verdict::Spaces { width: 4 });
}

/// A small deterministic generator (splitmix64): the property tests are
/// hermetic and reproducible from the seed in the failure message.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Any bytes: no panic, at most 1,000 leads, and nothing read past the
/// byte budget (the leads of a text equal those of its first 256 KiB).
#[test]
fn any_bytes_sample_within_bounds() {
    let alphabet = b" \t\n\r/*\"'#ax{}";
    for seed in 0..200u64 {
        let mut rng = Rng(seed);
        let len = rng.below(if seed % 10 == 0 { 400_000 } else { 4_000 });
        let bytes: Vec<u8> = (0..len)
            .map(|_| {
                if rng.below(8) == 0 {
                    rng.next() as u8
                } else {
                    alphabet[rng.below(alphabet.len())]
                }
            })
            .collect();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let rope = ropey::Rope::from_str(&text);
        let leads = sample(&rope);
        assert!(leads.len() <= SAMPLE_LINES, "seed {seed}");
        let verdict = indent::verdict(&indent::tally(&leads));
        assert_eq!(detect_indent(&rope).verdict, verdict, "seed {seed}");
    }
}

/// How one generated tree is printed.
#[derive(Clone, Copy, Debug)]
enum Unit {
    Spaces(usize),
    Tabs,
}

/// Lines that blinded the old lexer: quotes, a glob, a raw string, a
/// comment character. None opens a line with `/*`.
const NOISE: [&str; 6] = [
    "c == '\"'",
    "for f in src/*.c",
    "re.compile(r\"\\w+\")",
    "\" a Vim comment",
    "# a note with a \" quote",
    "s = \"/* not a comment\"",
];

fn print_tree(rng: &mut Rng, unit: Unit, depth: usize, out: &mut String, budget: &mut usize) {
    let lead = |depth: usize| match unit {
        Unit::Spaces(width) => " ".repeat(width * depth),
        Unit::Tabs => "\t".repeat(depth),
    };
    let children = 1 + rng.below(4);
    for _ in 0..children {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        match rng.below(6) {
            0 if depth < 6 => {
                out.push_str(&format!("{}block {{\n", lead(depth)));
                print_tree(rng, unit, depth + 1, out, budget);
                out.push_str(&format!("{}}}\n", lead(depth)));
            }
            1 => out.push('\n'),
            2 => {
                let noise = NOISE[rng.below(NOISE.len())];
                out.push_str(&format!("{}{noise}\n", lead(depth)));
            }
            _ => out.push_str(&format!("{}statement;\n", lead(depth))),
        }
    }
}

/// A block tree printed at `k` spaces or with tabs, with noise and blank
/// lines scattered through it, detects as printed.
#[test]
fn generated_trees_detect_as_printed() {
    for seed in 0..400u64 {
        let mut rng = Rng(seed);
        let unit = match rng.below(5) {
            0 => Unit::Spaces(2),
            1 => Unit::Spaces(3),
            2 => Unit::Spaces(4),
            3 => Unit::Spaces(8),
            _ => Unit::Tabs,
        };
        let mut text = String::from("top {\n");
        match unit {
            Unit::Spaces(width) => text.push_str(&" ".repeat(width)),
            Unit::Tabs => text.push('\t'),
        }
        text.push_str("first;\n");
        let mut budget = 40 + rng.below(200);
        print_tree(&mut rng, unit, 1, &mut text, &mut budget);
        text.push_str("}\n");
        let wanted = match unit {
            Unit::Spaces(width) => Verdict::Spaces {
                width: width as u32,
            },
            Unit::Tabs => Verdict::Tabs,
        };
        assert_eq!(detect(&text), wanted, "seed {seed}, {unit:?}:\n{text}");
    }
}
