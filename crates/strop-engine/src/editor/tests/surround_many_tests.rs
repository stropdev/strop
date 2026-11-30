//! Surround finished (pending-key cards RFC §3, #346): every cursor and
//! every selection, the nearest pair, punctuation pairs, counts, the
//! Visual line form, and the pair shown before the last key.

use super::*;

fn text(e: &Editor) -> String {
    e.buf().text().to_string()
}

/// `Space c` then `msiw"`, `md"` or `mr"(` changed the first cursor only.
#[test]
fn surround_acts_at_every_cursor() {
    let mut e = Editor::new(Buffer::from_text("one x\ntwo y\n"));
    e.feed_text(" cmsiw\"");
    assert_eq!(text(&e), "\"one\" x\n\"two\" y\n");
    assert_eq!(e.sels().count(), 2);
    e.feed_text("mr\"(");
    assert_eq!(text(&e), "(one) x\n(two) y\n");
    e.feed_text("md(");
    assert_eq!(text(&e), "one x\ntwo y\n");
    // one undo step takes the whole batch back
    e.feed_text("u");
    assert_eq!(text(&e), "(one) x\n(two) y\n");
}

/// Two cursors inside one pair change it once.
#[test]
fn two_cursors_in_one_pair_change_it_once() {
    let mut e = Editor::new(Buffer::from_text("(a\nb)\n"));
    e.feed_text("l cmd(");
    assert_eq!(text(&e), "a\nb\n");
    let mut e = Editor::new(Buffer::from_text("(a\nb)\n"));
    e.feed_text("l cmr([");
    assert_eq!(text(&e), "[a\nb]\n");
}

/// `gb gb ms"` wrapped the first occurrence only.
#[test]
fn visual_ms_wraps_every_occurrence() {
    let mut e = Editor::new(Buffer::from_text("foo bar foo\n"));
    e.feed_text("gbgbms\"");
    assert_eq!(text(&e), "\"foo\" bar \"foo\"\n");
}

/// `V ms{` put the closing brace at the start of the next line.
#[test]
fn visual_line_ms_puts_each_brace_on_its_own_line() {
    let mut e = Editor::new(Buffer::from_text("  wrap me up\nline2\n"));
    let unit = e.cur_indent().units(1);
    e.feed_text("Vms{");
    assert_eq!(text(&e), format!("  {{\n{unit}  wrap me up\n  }}\nline2\n"));
}

/// `mss)` and `msiw*` once waited for Esc: both complete.
#[test]
fn line_and_punctuation_pairs_complete() {
    let mut e = Editor::new(Buffer::from_text("  make it\n"));
    e.feed_text("mss)");
    assert_eq!(text(&e), "  (make it)\n");
    let mut e = Editor::new(Buffer::from_text("make it\n"));
    e.feed_text("msiw*");
    assert_eq!(text(&e), "*make* it\n");
    e.feed_text("mr*_");
    assert_eq!(text(&e), "*make* it\n", "* is no pair to find: refused");
}

/// `m` as the pair is the nearest pair of any kind; `im` `am` are its
/// objects.
#[test]
fn m_is_the_nearest_pair() {
    let mut e = Editor::new(Buffer::from_text("f([a, \"b c\"])\n"));
    e.feed_text("fbmdm");
    assert_eq!(text(&e), "f([a, b c])\n");
    e.feed_text("mrm{");
    assert_eq!(text(&e), "f({a, b c})\n");
    let mut e = Editor::new(Buffer::from_text("f([a, \"b c\"])\n"));
    e.feed_text("fbdim");
    assert_eq!(text(&e), "f([a, \"\"])\n");
    let mut e = Editor::new(Buffer::from_text("f([a, \"b c\"])\n"));
    e.feed_text("fbvamd");
    assert_eq!(text(&e), "f([a, ])\n");
}

/// A count picks the pair: `2md(` takes the second parentheses out.
#[test]
fn a_count_picks_the_pair() {
    let mut e = Editor::new(Buffer::from_text("f(g(x))\n"));
    e.feed_text("fx2md(");
    assert_eq!(text(&e), "fg(x)\n");
    let mut e = Editor::new(Buffer::from_text("f([x])\n"));
    e.feed_text("fx2mdm");
    assert_eq!(text(&e), "f[x]\n");
}

/// The pair is shown before the last key: after `mr` and a pair, the
/// painted ranges are exactly the bytes the replacement edits, for every
/// pair in the table.
#[test]
fn the_painted_delimiters_are_the_edited_bytes() {
    for row in strop_grammar::PAIRS {
        let before = format!("say {}hi{} now\n", row.open, row.close);
        let mut e = Editor::new(Buffer::from_text(&before));
        e.feed_text(&format!("fhmr{}", row.open));
        let (painted, _) = e.preview().unwrap().expect("the pair is painted");
        e.feed_text("-");
        let after = text(&e);
        let edited: Vec<strop_core::Range> = before
            .bytes()
            .zip(after.bytes())
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(at, _)| strop_core::Range::charwise(at, at + 1))
            .collect();
        assert_eq!(painted, edited, "{before:?} → {after:?}");
    }
}

/// `ms` and a motion paints what every cursor will wrap.
#[test]
fn ms_paints_what_it_will_wrap() {
    let mut e = Editor::new(Buffer::from_text("one x\ntwo y\n"));
    e.feed_text(" cmsiw");
    let (painted, _) = e.preview().unwrap().expect("the targets are painted");
    let spans: Vec<(usize, usize)> = painted
        .iter()
        .map(|range| (range.start.get(), range.end.get()))
        .collect();
    assert_eq!(spans, vec![(0, 3), (6, 9)]);
}

/// Seeded xorshift: the property's cases are a function of the seed.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x % n.max(1) as u64) as usize
    }
}

/// The property (RFC §3): a surround at N cursors whose targets are apart
/// equals the same surround at each cursor alone, last cursor first.
#[test]
fn n_cursors_equal_one_at_a_time() {
    const WORDS: &[&str] = &[
        "(ab)", "[cd ef]", "{g}", "\"hi j\"", "'k'", "<lm>", "nop", "`q r`",
    ];
    const COMMANDS: &[&str] = &[
        "msiw\"", "msaw(", "ms$*", "mss{", "mdm", "md(", "md[", "md\"", "mrm<", "mr[(", "mr\"'",
        "2mdm",
    ];
    let mut rng = Rng(0x5eed_cafe);
    for case in 0..300 {
        let lines = 2 + rng.below(4);
        let mut text = String::new();
        let mut columns = Vec::new();
        for _ in 0..lines {
            let words: Vec<&str> = (0..1 + rng.below(3))
                .map(|_| WORDS[rng.below(WORDS.len())])
                .collect();
            let line = words.join(" ");
            columns.push(rng.below(line.len()));
            text.push_str(&line);
            text.push('\n');
        }
        let command = COMMANDS[rng.below(COMMANDS.len())];
        let starts: Vec<usize> = {
            let buf = Buffer::from_text(&text);
            (0..lines)
                .map(|line| buf.line_start(line) + columns[line])
                .collect()
        };
        // all cursors at once: the primary on the first line, the rest below
        let mut many = Editor::new(Buffer::from_text(&text));
        many.set_head(starts[0]);
        for &at in &starts[1..] {
            many.sels_mut().plant_extra(at);
        }
        many.feed_text(command);
        // one at a time, last cursor first: every target is on its own line
        let mut one = Editor::new(Buffer::from_text(&text));
        for &at in starts.iter().rev() {
            one.set_head(at);
            one.feed_text(command);
            one.feed_text("<esc>");
        }
        assert_eq!(
            many.buf().text().to_string(),
            one.buf().text().to_string(),
            "case {case}: {command:?} at {starts:?} on {text:?}"
        );
    }
}
