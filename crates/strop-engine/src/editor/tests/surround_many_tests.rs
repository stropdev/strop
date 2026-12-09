//! Surround finished (pending-key cards RFC §3, #346): every cursor and
//! every selection, the nearest pair, punctuation pairs, counts, the
//! Visual line form, and the pair shown before the last key.

use super::*;

fn text(e: &Editor) -> String {
    e.buf().text().to_string()
}

/// `V ms{` put the closing brace at the start of the next line.
#[test]
fn visual_line_ms_puts_each_brace_on_its_own_line() {
    let mut e = Editor::new(Buffer::from_text("  wrap me up\nline2\n"));
    let unit = e.cur_indent().units(1);
    e.feed_text("Vms{");
    assert_eq!(text(&e), format!("  {{\n{unit}  wrap me up\n  }}\nline2\n"));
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
