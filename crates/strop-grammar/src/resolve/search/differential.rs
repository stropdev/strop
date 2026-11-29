//! The seeded differential (#320): random patterns from the parser's
//! grammar × random buffers, the regex engine against the backtracking
//! engine it replaces. Every difference must be one of the listed
//! divergences; anything else fails with the counterexample.

use super::*;

struct Rng(u64);

impl Rng {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// A pattern rendered in magic (`m`) and very magic (`v`) spelling.
struct Gen {
    very: bool,
    markers: bool,
    groups: usize,
}

impl Gen {
    fn spell(&self, magic: &str, very: &str) -> String {
        if self.very {
            very.to_string()
        } else {
            magic.to_string()
        }
    }

    fn alt(&mut self, rng: &mut Rng, depth: usize) -> String {
        let mut out = self.seq(rng, depth);
        while rng.below(5) == 0 {
            out.push_str(&self.spell("\\|", "|"));
            out.push_str(&self.seq(rng, depth));
        }
        out
    }

    fn seq(&mut self, rng: &mut Rng, depth: usize) -> String {
        let mut out = String::new();
        for _ in 0..rng.below(4) {
            out.push_str(&self.piece(rng, depth));
        }
        out
    }

    fn piece(&mut self, rng: &mut Rng, depth: usize) -> String {
        let (atom, repeatable) = self.atom(rng, depth);
        if !repeatable || rng.below(3) != 0 {
            return atom;
        }
        let quant = match rng.below(9) {
            0 => "*".to_string(),
            1 => self.spell("\\+", "+"),
            2 => self.spell("\\=", "="),
            3 => self.spell("\\?", "?"),
            4 => self.spell("\\{1,2}", "{1,2}"),
            5 => self.spell("\\{-1,2}", "{-1,2}"),
            6 => self.spell("\\{-}", "{-}"),
            7 => self.spell("\\{2}", "{2}"),
            _ => self.spell("\\{,3}", "{,3}"),
        };
        atom + &quant
    }

    /// An atom and whether a quantifier may follow it.
    fn atom(&mut self, rng: &mut Rng, depth: usize) -> (String, bool) {
        const LITERALS: &[&str] = &[
            "a", "b", "A", "k", "K", "é", "É", " ", "_", "-", "x", "\\r", "\\n", "\\t",
        ];
        const CLASSES: &[&str] = &[
            "[ab]",
            "[^a]",
            "[a-c]",
            "[^ \\t]",
            "[[:alpha:]]",
            "[[:space:]]",
            "[é-ë]",
            "[^é]",
            "[\\r]",
            "[^\\n]",
            "\\_[ab]",
            "\\_[^a]",
            "\\w",
            "\\W",
            "\\s",
            "\\S",
            "\\d",
            "\\a",
            "\\u",
            "\\l",
            "\\_s",
            "\\_w",
            ".",
            "\\_.",
            "\\%d97",
            "\\%u212a",
            "[]",
        ];
        match rng.below(14) {
            0..=4 => (rng.pick(LITERALS).to_string(), true),
            5..=7 => (rng.pick(CLASSES).to_string(), true),
            8 if depth > 0 => {
                self.groups += 1;
                let inner = self.alt(rng, depth - 1);
                (
                    self.spell(&format!("\\({inner}\\)"), &format!("({inner})")),
                    true,
                )
            }
            9 if depth > 0 => {
                let inner = self.alt(rng, depth - 1);
                (
                    self.spell(&format!("\\%({inner}\\)"), &format!("%({inner})")),
                    true,
                )
            }
            10 => {
                let anchor = match rng.below(6) {
                    0 => self.spell("\\<", "<"),
                    1 => self.spell("\\>", ">"),
                    2 => self.spell("\\%^", "%^"),
                    3 => self.spell("\\%$", "%$"),
                    4 => self.spell("\\_^", "\\_^"),
                    _ => self.spell("\\_$", "\\_$"),
                };
                (anchor, false)
            }
            11 if self.markers => (rng.pick(&["\\zs", "\\ze"]).to_string(), false),
            12 => (
                self.spell(
                    &format!("\\%[{}{}]", rng.pick(LITERALS), rng.pick(LITERALS)),
                    &format!("%[{}{}]", rng.pick(LITERALS), rng.pick(LITERALS)),
                ),
                false,
            ),
            _ => (rng.pick(&["ab", "a", "kA", "é"]).to_string(), true),
        }
    }
}

fn pattern(rng: &mut Rng, whole_word: bool) -> String {
    let mut gen = Gen {
        very: rng.below(3) == 0,
        markers: !whole_word,
        groups: 0,
    };
    let mut body = String::new();
    // magic `^` and `$` only anchor at a branch's edges
    if rng.below(6) == 0 {
        body.push('^');
    }
    body.push_str(&gen.alt(rng, 2));
    if rng.below(6) == 0 {
        body.push('$');
    }
    let case = match rng.below(4) {
        0 => "\\c",
        1 => "\\C",
        _ => "",
    };
    if gen.very {
        format!("\\v{case}{body}")
    } else {
        format!("{case}{body}")
    }
}

fn buffer(rng: &mut Rng) -> String {
    const UNITS: &[&str] = &[
        "a", "a", "b", "A", "B", "k", "K", "x", " ", " ", "_", "-", "\n", "\n", "\r\n", "\r", "é",
        "É", "\u{212A}", "\t", "ab",
    ];
    let mut text: String = (0..rng.below(24)).map(|_| rng.pick(UNITS)).collect();
    if rng.below(12) == 0 {
        // long enough to span several rope chunks: matches cross edges
        let filler: String = (0..rng.below(40)).map(|_| rng.pick(UNITS)).collect();
        let tail = text.clone();
        while text.len() < 2500 + rng.below(2000) {
            text.push_str(&filler);
            text.push_str(rng.pick(UNITS));
        }
        text.push_str(&tail);
    }
    text
}

type Walk = Vec<(SearchMatch, Vec<Option<SearchMatch>>)>;

/// Everything one engine answers for one query on one text.
#[derive(Debug, PartialEq)]
struct Answers {
    walk: Walk,
    forward: Vec<Option<SearchMatch>>,
    backward: Vec<Option<SearchMatch>>,
}

fn cuts(text: &str) -> Vec<usize> {
    let all: Vec<usize> = (0..=text.len())
        .filter(|at| text.is_char_boundary(*at))
        .collect();
    if all.len() <= 64 {
        return all;
    }
    let step = all.len() / 40;
    all.into_iter().step_by(step).collect()
}

fn new_answers(buf: &Buffer, q: &CompiledQuery, cuts: &[usize]) -> Result<Answers, QueryError> {
    let mut walk = Vec::new();
    visit_captures(buf, q, 0, |hit, groups| {
        walk.push((hit, groups.to_vec()));
        ControlFlow::Continue(())
    })?;
    let mut answers = Answers {
        walk,
        forward: Vec::new(),
        backward: Vec::new(),
    };
    for at in cuts {
        answers.forward.push(forward(buf, *at, q)?);
        answers.backward.push(backward(buf, *at, q)?);
    }
    Ok(answers)
}

fn old_answers(
    buf: &Buffer,
    q: &CompiledQuery,
    cuts: &[usize],
    leftmost_first: bool,
    loop_exit: bool,
) -> Result<Answers, QueryError> {
    crate::query::exec::LEFTMOST_FIRST.with(|flag| flag.set(leftmost_first));
    crate::query::exec::LOOP_EXIT.with(|flag| flag.set(loop_exit));
    let run = || -> Result<Answers, QueryError> {
        let mut walk = Vec::new();
        old::visit_captures(buf, q, 0, |hit, groups| {
            walk.push((hit, groups.to_vec()));
            ControlFlow::Continue(())
        })?;
        let mut answers = Answers {
            walk,
            forward: Vec::new(),
            backward: Vec::new(),
        };
        for at in cuts {
            answers.forward.push(old::forward(buf, *at, q)?);
            answers.backward.push(old::backward(buf, *at, q)?);
        }
        Ok(answers)
    };
    let answers = run();
    crate::query::exec::LEFTMOST_FIRST.with(|flag| flag.set(false));
    crate::query::exec::LOOP_EXIT.with(|flag| flag.set(false));
    answers
}

/// The listed divergences (docs/vim-compat.md), each with the change to
/// one side that removes it: the explanation is checked, not assumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Divergence {
    /// Leftmost-first takes the preferred match even when it is empty;
    /// the old engine went on looking for a non-empty one (old side:
    /// switch that search off).
    EmptyFirst,
    /// Unicode simple case folding: KELVIN SIGN folds with `k` and `K`
    /// in collections too (text: replace it with an uncased letter).
    UnicodeFold,
    /// `$` before a lone `\r` (the `EndCRLF` look) is a line end to the
    /// regex engine (text: replace the lone `\r`).
    DollarBeforeLoneCr,
    /// A loop pass that matches nothing ends the loop and keeps its
    /// groups (`\(\)*` sets `\1`; `\(\|k\)*` stops before `k`); the old
    /// engine failed such a pass and backtracked into the loop body (old
    /// side: let the pass leave the loop).
    EmptyLoopPass,
}

fn replace_lone_cr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(if c == '\r' && chars.peek() != Some(&'\n') {
            'x'
        } else {
            c
        });
    }
    out
}

/// Whether the pattern has a `$` that is not final, or one under the
/// whole-word flag, whose end look is checked after it: only those are
/// `EndCRLF` looks. A final `$` holds before `\r\n` only, as in Vim.
fn loose_dollar(pat: &str, whole_word: bool) -> bool {
    (whole_word && pat.contains('$'))
        || pat.match_indices("\\_$").any(|(at, m)| {
            let rest = &pat[at + m.len()..];
            !rest.is_empty() && !rest.starts_with("\\|") && !rest.starts_with('|')
        })
}

/// The smallest set of listed divergences that explains every
/// difference, or `None` when they do not.
fn explain(pat: &str, whole_word: bool, text: &str, q: &CompiledQuery) -> Option<Vec<Divergence>> {
    use Divergence::*;
    let folds = q.program().fold;
    let mut options = vec![EmptyFirst, EmptyLoopPass];
    if folds && text.contains('\u{212A}') {
        options.push(UnicodeFold);
    }
    if loose_dollar(pat, whole_word) && replace_lone_cr(text) != text {
        options.push(DollarBeforeLoneCr);
    }
    for size in 1..=options.len() {
        for mask in 0u32..(1 << options.len()) {
            if mask.count_ones() as usize != size {
                continue;
            }
            let set: Vec<Divergence> = (0..options.len())
                .filter(|i| mask & (1 << i) != 0)
                .map(|i| options[i])
                .collect();
            let mut text = text.to_string();
            if set.contains(&UnicodeFold) {
                text = text.replace('\u{212A}', "\u{3131}");
            }
            if set.contains(&DollarBeforeLoneCr) {
                text = replace_lone_cr(&text);
            }
            let buf = Buffer::from_text(&text);
            let cuts = cuts(&text);
            let (Ok(new), Ok(old)) = (
                new_answers(&buf, q, &cuts),
                old_answers(
                    &buf,
                    q,
                    &cuts,
                    set.contains(&EmptyFirst),
                    set.contains(&EmptyLoopPass),
                ),
            ) else {
                continue;
            };
            if new == old {
                return Some(set);
            }
        }
    }
    None
}

#[test]
fn the_regex_engine_answers_as_the_backtracking_engine_did() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    let mut divergences = std::collections::BTreeMap::<Vec<Divergence>, usize>::new();
    let mut unlisted = Vec::new();
    for case in 0..6000 {
        let whole_word = rng.below(5) == 0;
        let pat = pattern(&mut rng, whole_word);
        let text = buffer(&mut rng);
        let buf = Buffer::from_text(&text);
        let Ok(q) = CompiledQuery::compile(&pat, whole_word) else {
            *counts.entry("refused by the parser").or_default() += 1;
            continue;
        };
        let ctx = || format!("case {case}: {pat:?} (whole word {whole_word}) on {text:?}");
        let cuts = cuts(&text);
        let old = match old_answers(&buf, &q, &cuts, false, false) {
            Ok(old) => old,
            Err(QueryError::TooComplex) => {
                *counts.entry("old engine over its step budget").or_default() += 1;
                continue;
            }
            Err(e) => panic!("{}: old engine: {e}", ctx()),
        };
        let new = new_answers(&buf, &q, &cuts).unwrap_or_else(|e| panic!("{}: new: {e}", ctx()));
        *counts.entry("compared").or_default() += 1;
        if buf.len_bytes() > 2048 {
            *counts.entry("compared across rope chunks").or_default() += 1;
        }
        if new == old {
            *counts.entry("identical").or_default() += 1;
            continue;
        }
        match explain(&pat, whole_word, &text, &q) {
            Some(set) => *divergences.entry(set).or_default() += 1,
            None => unlisted.push(format!(
                "{}:\n new {:?}\n old {:?}\n leftmost-first old {:?}",
                ctx(),
                new,
                old,
                old_answers(&buf, &q, &cuts, true, true)
            )),
        }
    }
    eprintln!("differential: {counts:?}\nlisted divergences: {divergences:?}");
    assert!(
        counts.get("compared").copied().unwrap_or(0) > 4000,
        "{counts:?}"
    );
    assert!(
        unlisted.is_empty(),
        "{} unlisted differences:\n{}",
        unlisted.len(),
        unlisted[..unlisted.len().min(20)].join("\n")
    );
}
