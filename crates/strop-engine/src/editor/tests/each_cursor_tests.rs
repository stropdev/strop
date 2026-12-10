//! Each cursor or one (many-selections RFC §1, §2; #348): every editing
//! command acts at every cursor as one undo step, cursors that meet become
//! one, and undo returns the cursors the step began from.

use super::*;

fn text(e: &Editor) -> String {
    e.buf().text().to_string()
}

fn two(text: &str) -> Editor {
    let mut e = Editor::new(Buffer::from_text(text));
    e.fixture_add_cursor_below();
    assert_eq!(e.sels().count(), 2);
    e
}

/// `~`, `rZ`, `J` and `Ctrl-A` changed only the first cursor's text.
#[test]
fn leaf_edits_act_at_every_cursor() {
    let mut e = two("ab\ncd\n");
    e.feed_text("~");
    assert_eq!(text(&e), "Ab\nCd\n");
    assert_eq!(e.sels().heads(), vec![1, 4]);
    let mut e = two("ab\ncd\n");
    e.feed_text("rZ");
    assert_eq!(text(&e), "Zb\nZd\n");
    let mut e = two("x 1\ny 9\n");
    e.feed_text("<c-a>");
    assert_eq!(text(&e), "x 2\ny 10\n");
    assert_eq!(e.sels().heads(), vec![2, 7]);
    e.feed_text("3<c-x>");
    assert_eq!(text(&e), "x -1\ny 7\n");
    let mut e = Editor::new(Buffer::from_text("a\nb\nc\nd\n"));
    e.sels_mut().plant_extra(4);
    e.feed_text("J");
    assert_eq!(text(&e), "a b\nc d\n");
    assert_eq!(e.sels().heads(), vec![1, 5]);
    // one undo step takes the whole batch back, cursors and all
    e.feed_text("u");
    assert_eq!(text(&e), "a\nb\nc\nd\n");
    assert_eq!(e.sels().heads(), vec![0, 4]);
}

/// Two cursors on one number change it once; two on one line join once.
#[test]
fn cursors_whose_targets_meet_act_once() {
    let mut e = Editor::new(Buffer::from_text("n = 41;\n"));
    e.feed_text("4l");
    e.sels_mut().plant_extra(5);
    e.feed_text("<c-a>");
    assert_eq!(text(&e), "n = 42;\n");
    assert_eq!(e.sels().count(), 1);
    let mut e = Editor::new(Buffer::from_text("a b\nc\n"));
    e.sels_mut().plant_extra(2);
    e.feed_text("J");
    assert_eq!(text(&e), "a b c\n");
    assert_eq!(e.sels().count(), 1);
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

/// The property (RFC, proof obligations): an each row at N cursors whose
/// targets are apart equals the row at each cursor alone, last cursor
/// first, and one undo step takes it back. A cursor on every other line
/// keeps even `J`'s targets apart.
#[test]
fn n_cursors_equal_one_at_a_time() {
    const WORDS: &[&str] = &["ab", "Cd", "x1", "42", "0x1f", "-7", "é", "  ", "q_r"];
    const COMMANDS: &[&str] = &[
        "~", "3~", "rZ", "2rq", "<c-a>", "5<c-x>", "J", "gJ", "A;<esc>", "I-<esc>", "a+<esc>",
        "o<esc>", "x", "dw", "cwz<esc>", "gUiw", ">>",
    ];
    let mut rng = Rng(0x5eed_eac4);
    for case in 0..400 {
        let lines = 2 * (2 + rng.below(3));
        let mut source = String::new();
        let mut columns = Vec::new();
        for _ in 0..lines {
            let words: Vec<&str> = (0..1 + rng.below(3))
                .map(|_| WORDS[rng.below(WORDS.len())])
                .collect();
            let line = words.join(" ");
            let chars: Vec<usize> = line.char_indices().map(|(at, _)| at).collect();
            columns.push(chars[rng.below(chars.len())]);
            source.push_str(&line);
            source.push('\n');
        }
        let command = COMMANDS[rng.below(COMMANDS.len())];
        // a cursor on every other line, and a line between for `J`
        let starts: Vec<usize> = {
            let buf = Buffer::from_text(&source);
            (0..lines)
                .step_by(2)
                .map(|line| buf.line_start(line) + columns[line])
                .collect()
        };
        let mut many = Editor::new(Buffer::from_text(&source));
        many.set_head(starts[0]);
        for &at in &starts[1..] {
            many.sels_mut().plant_extra(at);
        }
        many.feed_text(command);
        let mut one = Editor::new(Buffer::from_text(&source));
        for &at in starts.iter().rev() {
            one.set_head(at);
            one.feed_text(command);
            one.feed_text("<esc>");
        }
        assert_eq!(
            text(&many),
            text(&one),
            "case {case}: {command:?} at {starts:?} on {source:?}"
        );
        many.feed_text("u");
        assert_eq!(
            text(&many),
            source,
            "case {case}: {command:?} undoes as one step"
        );
    }
}
