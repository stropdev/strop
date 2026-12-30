//! `POS-1` to `POS-3` and `POS-11`, at random: documents, position holders and edit batches
//! drawn from a seed, against a reference that knows only plain offsets.
//!
//! The compile-time destructuring of `holders::remap` proves every holder is reached; this
//! proves each is moved correctly (#454 was a holder reached and moved wrongly). Two documents
//! hold marks (with the line rule), `gv` and `gi` rows, and jump records (caret, anchor, view
//! top, extra selections); a batch lands on one of them; afterwards the holders of the edited
//! document match the reference and the holders of the other are untouched (`POS-2`).
//!
//! The reference classifies a point once against the batch in the coordinates it was written
//! in (right affinity: at or after an edit's end it shifts, inside it collapses to the start);
//! the code folds the same rule over the journal back to front, so agreement is the
//! composition property of `proofs/Kernel/EditMap.lean` observed through the editor. Rows
//! follow Vim's lines: the reference applies the edits to a plain `String` one by one.
//!
//! Collection excerpts are not here: a source edit rebuilds a real collection's view, and a
//! collection made up for the test is invalidated by that rebuild, so they are checked on real
//! collections (`collections/tests/convergence.rs`, `quickfix.rs::cdo_runs_normal_keys_and_line_commands_at_every_hit`,
//! which kills the hit-anchor remap mutant).
//! The active pane's own selection is not here: the command moves it (D-009).
//! `STROP_HOLDER_SEEDS=n` runs seeds 1..=n; a failure prints the seed and the operations.
use super::jumps::JumpRecord;
use super::visual::LastVisual;
use super::*;
use crate::world::LinePos;
use strop_core::id::{ByteOffset, DocumentId};
use strop_core::selection::Selection;
use strop_core::{Buffer, MotionShape, Range, Replacement};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const TEXTS: [&str; 2] = [
    "héllo\nwörld\nαβγ\nplain line\n\nlast",
    "one\ntwo\nthree\nfour\nfive\nsix\n",
];
const SNIPPETS: [&str; 7] = ["", "x", "é", "line\n", "a\nb\n", "\n", "tail"];
const MARKS: [char; 5] = ['a', 'b', 'c', 'd', 'e'];

fn boundaries(text: &str) -> Vec<usize> {
    (0..=text.len())
        .filter(|&at| text.is_char_boundary(at))
        .collect()
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
    starts
}

fn row_of(text: &str, at: usize) -> usize {
    text.as_bytes()[..at]
        .iter()
        .copied()
        .filter(|byte| *byte == b'\n')
        .count()
}

fn column_of(text: &str, at: usize) -> usize {
    at - text.as_bytes()[..at]
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |newline| newline + 1)
}

/// What `LinePos::offset` says for a (row, column) in `text`.
fn offset_of(text: &str, row: usize, column: usize) -> usize {
    let starts = line_starts(text);
    let start = starts.get(row).copied().unwrap_or(text.len());
    let next = starts.get(row + 1).copied().unwrap_or(text.len());
    start.saturating_add(column).min(next)
}

/// One replacement of a batch, in the coordinates of the text before the batch.
#[derive(Clone, Debug)]
struct Cut {
    start: usize,
    end: usize,
    text: &'static str,
}

/// A point through a batch, classified once against the original coordinates.
fn through(point: usize, cuts: &[Cut]) -> usize {
    let mut shift: isize = 0;
    for cut in cuts {
        if cut.start <= point && point < cut.end {
            return (cut.start as isize + shift) as usize;
        }
        if cut.end <= point {
            shift += cut.text.len() as isize - (cut.end - cut.start) as isize;
        }
    }
    (point as isize + shift) as usize
}

/// Vim: a mark goes with its line. A deletion from column 0 to column 0 takes the lines it
/// covers, and the marks on them.
fn mark_dies(point: usize, cuts: &[Cut], text: &str) -> bool {
    cuts.iter().any(|cut| {
        cut.text.is_empty()
            && cut.start < cut.end
            && column_of(text, cut.start) == 0
            && column_of(text, cut.end) == 0
            && cut.start <= point
            && point < cut.end
    })
}

/// A row through a batch, the edits applied back to front to a plain `String`, each judged in
/// the rows it addressed. Returns the row and the text after the batch.
fn rows_through(row: usize, cuts: &[Cut], text: &str) -> (usize, String) {
    let mut text = text.to_string();
    let mut row = row;
    for cut in cuts.iter().rev() {
        let old_end_row = row_of(&text, cut.end);
        let opens_lines =
            column_of(&text, cut.start) == 0 && cut.start == cut.end && cut.text.ends_with('\n');
        text.replace_range(cut.start..cut.end, cut.text);
        let new_end_row = row_of(&text, cut.start + cut.text.len());
        row = if row > old_end_row || (opens_lines && row == old_end_row) {
            row - old_end_row + new_end_row
        } else {
            row.min(new_end_row)
        };
    }
    (row, text)
}

/// Document slot plus (row, column).
type SlotPoint = (usize, (usize, usize));
/// Document slot, anchor (row, column), head (row, column).
type SlotSpan = (usize, (usize, usize), (usize, usize));
/// Document slot, caret, anchor, view top, one extra selection.
type SlotJump = (usize, usize, usize, usize, (usize, usize));

#[derive(Clone, Debug, PartialEq)]
struct Holders {
    /// mark name, document slot, offset
    marks: Vec<(char, usize, usize)>,
    /// `gv`: document slot, anchor (row, column), head (row, column)
    visual: Option<SlotSpan>,
    /// `gi`: document slot, (row, column)
    insert: Option<SlotPoint>,
    /// jump records: document slot, caret, anchor, view top, one extra selection
    jumps: Vec<SlotJump>,
}

#[derive(Clone, Debug)]
enum Op {
    Land { slot: usize, cuts: Vec<Cut> },
}

fn point(rng: &mut Rng, text: &str) -> usize {
    let at = boundaries(text);
    at[rng.below(at.len())]
}

fn make_holders(rng: &mut Rng, texts: &[String; 2]) -> Holders {
    let mut holders = Holders {
        marks: Vec::new(),
        visual: None,
        insert: None,
        jumps: Vec::new(),
    };
    for name in MARKS {
        if rng.below(10) < 8 {
            let slot = rng.below(2);
            holders.marks.push((name, slot, point(rng, &texts[slot])));
        }
    }
    let at = |rng: &mut Rng, slot: usize| {
        let offset = point(rng, &texts[slot]);
        (
            row_of(&texts[slot], offset),
            column_of(&texts[slot], offset),
        )
    };
    let slot = rng.below(2);
    holders.visual = Some((slot, at(rng, slot), at(rng, slot)));
    let slot = rng.below(2);
    holders.insert = Some((slot, at(rng, slot)));
    for _ in 0..rng.below(4) + 2 {
        let slot = rng.below(2);
        let text = &texts[slot];
        holders.jumps.push((
            slot,
            point(rng, text),
            point(rng, text),
            point(rng, text),
            (point(rng, text), point(rng, text)),
        ));
    }
    holders
}

fn make_cuts(rng: &mut Rng, text: &str) -> Vec<Cut> {
    let lines_only = rng.below(100) < 45;
    let pool = if lines_only {
        line_starts(text)
    } else {
        boundaries(text)
    };
    let count = rng.below(3) + 1;
    let mut points: Vec<usize> = (0..count * 2)
        .map(|_| pool[rng.below(pool.len())])
        .collect();
    points.sort_unstable();
    let mut cuts: Vec<Cut> = Vec::new();
    for pair in points.chunks(2) {
        let (start, end) = (pair[0], pair[1]);
        // starts strictly ascend and no edit reaches into the next
        if cuts
            .last()
            .is_some_and(|last| last.end > start || last.start == start)
        {
            continue;
        }
        let deleting = rng.below(100) < 40;
        let snippet = if deleting {
            ""
        } else {
            SNIPPETS[rng.below(SNIPPETS.len())]
        };
        if start == end && snippet.is_empty() {
            continue;
        }
        cuts.push(Cut {
            start,
            end,
            text: snippet,
        });
    }
    cuts
}

fn raw(start: usize, end: usize) -> Range {
    Range {
        start: ByteOffset::new(start),
        end: ByteOffset::new(end),
        shape: MotionShape::Characterwise { inclusive: false },
    }
}

fn plant(editor: &mut Editor, ids: &[DocumentId; 2], holders: &Holders) {
    editor.editing.places.marks.clear();
    for &(name, slot, offset) in &holders.marks {
        editor
            .editing
            .places
            .marks
            .insert(name, (ids[slot], offset));
    }
    let linepos = |editor: &Editor, slot: usize, (row, col): (usize, usize)| {
        let buf = &editor.world.docs.get(ids[slot]).unwrap().buf();
        let at = buf.line_start(row).saturating_add(col);
        LinePos::at(buf, at.min(buf.len_bytes()))
    };
    if let Some((slot, anchor, head)) = holders.visual {
        editor.editing.places.last_visual = Some(LastVisual {
            document: ids[slot],
            anchor: linepos(editor, slot, anchor),
            head: linepos(editor, slot, head),
            mode: Mode::Visual,
        });
    }
    if let Some((slot, at)) = holders.insert {
        editor.editing.places.last_insert_pos = Some((ids[slot], linepos(editor, slot, at)));
    }
    let pane = &mut editor.world.windows.panes[0];
    pane.jumps.entries.clear();
    for &(slot, caret, anchor, top, (extra_anchor, extra_head)) in &holders.jumps {
        let hscroll = pane
            .jumps
            .entries
            .first()
            .map_or_else(Default::default, |r| r.hscroll);
        pane.jumps.entries.push(JumpRecord {
            document: ids[slot],
            offset: caret,
            view_top: top,
            hscroll,
            anchor,
            extras: vec![Selection {
                anchor: extra_anchor,
                head: extra_head,
            }],
        });
    }
}

/// The holders the reference expects after a batch on `slot`.
fn expect(holders: &Holders, slot: usize, cuts: &[Cut], texts: &[String; 2]) -> Holders {
    let text = &texts[slot];
    let map = |at: usize| through(at, cuts);
    let mut next = holders.clone();
    next.marks = holders
        .marks
        .iter()
        .filter_map(|&(name, mark_slot, offset)| {
            if mark_slot != slot {
                return Some((name, mark_slot, offset));
            }
            (!mark_dies(offset, cuts, text)).then(|| (name, mark_slot, map(offset)))
        })
        .collect();
    let row = |place: (usize, usize)| (rows_through(place.0, cuts, text).0, place.1);
    if let Some((visual_slot, anchor, head)) = &mut next.visual {
        if *visual_slot == slot {
            *anchor = row(*anchor);
            *head = row(*head);
        }
    }
    if let Some((insert_slot, at)) = &mut next.insert {
        if *insert_slot == slot {
            *at = row(*at);
        }
    }
    for jump in &mut next.jumps {
        if jump.0 == slot {
            *jump = (
                jump.0,
                map(jump.1),
                map(jump.2),
                map(jump.3),
                (map(jump.4 .0), map((jump.4).1)),
            );
        }
    }
    next
}

fn observe(editor: &Editor, ids: &[DocumentId; 2], texts: &[String; 2]) -> Holders {
    let slot_of = |id: DocumentId| ids.iter().position(|&candidate| candidate == id).unwrap();
    let mut marks: Vec<(char, usize, usize)> = editor
        .editing
        .places
        .marks
        .iter()
        .map(|(&name, &(id, offset))| (name, slot_of(id), offset))
        .collect();
    marks.sort_unstable();
    // rows are observed as the (row, column) of the offset they resolve to
    let place = |slot: usize, at: LinePos| {
        let buf = &editor.world.docs.get(ids[slot]).unwrap().buf();
        let offset = at.offset(buf);
        (row_of(&texts[slot], offset), offset)
    };
    let visual = editor.editing.places.last_visual.as_ref().map(|last| {
        let slot = slot_of(last.document);
        let anchor = place(slot, last.anchor);
        let head = place(slot, last.head);
        (slot, (anchor.0, anchor.1), (head.0, head.1))
    });
    let insert = editor
        .editing
        .places
        .last_insert_pos
        .as_ref()
        .map(|&(id, at)| {
            let slot = slot_of(id);
            (slot, place(slot, at))
        });
    let jumps = editor.world.windows.panes[0]
        .jumps
        .entries
        .iter()
        .map(|record| {
            let extra = record.extras[0];
            (
                slot_of(record.document),
                record.offset,
                record.anchor,
                record.view_top,
                (extra.anchor, extra.head),
            )
        })
        .collect();
    Holders {
        marks,
        visual,
        insert,
        jumps,
    }
}

/// Normalise an expectation the way `observe` reads: rows as the offsets they resolve to in
/// the text after the batch, marks sorted.
fn resolve(expected: &Holders, texts: &[String; 2]) -> Holders {
    let mut out = expected.clone();
    out.marks.sort_unstable();
    let place = |slot: usize, (row, col): (usize, usize)| {
        let offset = offset_of(&texts[slot], row, col);
        (row_of(&texts[slot], offset), offset)
    };
    out.visual = expected.visual.map(|(slot, anchor, head)| {
        let (a, b) = (place(slot, anchor), place(slot, head));
        (slot, (a.0, a.1), (b.0, b.1))
    });
    out.insert = expected.insert.map(|(slot, at)| (slot, place(slot, at)));
    out
}

fn run(seed: u64, ops: &[Op], holders: &Holders) -> Option<String> {
    let mut texts = [TEXTS[0].to_string(), TEXTS[1].to_string()];
    let mut editor = Editor::new(Buffer::from_text(&texts[0]));
    let first = editor.current();
    let second = editor
        .world
        .docs
        .try_insert(Document::new(Buffer::from_text(&texts[1])))
        .unwrap();
    let ids = [first, second];
    plant(&mut editor, &ids, holders);
    let mut model = holders.clone();
    for (index, op) in ops.iter().enumerate() {
        let Op::Land { slot, cuts } = op;
        let base = editor.world.docs.get(ids[*slot]).unwrap().buf().revision();
        let edits = cuts
            .iter()
            .map(|cut| Replacement::new(raw(cut.start, cut.end), cut.text))
            .collect();
        let result = editor.apply(ids[*slot], base, edits, false);
        if let Err(error) = result {
            return Some(format!("seed {seed} op {index} {op:?}: refused: {error}"));
        }
        let raw_expected = expect(&model, *slot, cuts, &texts);
        let (_, after) = rows_through(0, cuts, &texts[*slot]);
        texts[*slot] = after;
        let expected = resolve(&raw_expected, &texts);
        let seen = observe(&editor, &ids, &texts);
        if editor.world.docs.get(ids[*slot]).unwrap().buf().text() != texts[*slot].as_str() {
            return Some(format!("seed {seed} op {index} {op:?}: the text differs"));
        }
        if seen != expected {
            return Some(format!(
                "seed {seed} op {index} {op:?}:\n  before {model:?}\n  text {:?}\n  expected {expected:?}\n  observed {seen:?}",
                texts[*slot]
            ));
        }
        // the model carries on from what the reference said, rows and held columns as they are
        model = raw_expected;
    }
    None
}

fn generate(seed: u64, steps: usize) -> (Holders, Vec<Op>) {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut texts = [TEXTS[0].to_string(), TEXTS[1].to_string()];
    let holders = make_holders(&mut rng, &texts);
    let mut ops = Vec::new();
    while ops.len() < steps {
        let slot = rng.below(2);
        let cuts = make_cuts(&mut rng, &texts[slot]);
        if cuts.is_empty() {
            continue;
        }
        texts[slot] = rows_through(0, &cuts, &texts[slot]).1;
        ops.push(Op::Land { slot, cuts });
    }
    (holders, ops)
}

/// Greedy shrinking: drop operations while the failure survives.
fn shrink(seed: u64, holders: &Holders, ops: &[Op]) -> Vec<Op> {
    let mut ops = ops.to_vec();
    let mut index = 0;
    while index < ops.len() {
        let mut candidate = ops.clone();
        candidate.remove(index);
        if run_valid(seed, &candidate, holders).is_some() {
            ops = candidate;
        } else {
            index += 1;
        }
    }
    ops
}

/// A candidate after shrinking may no longer be a valid batch for the text it meets.
fn run_valid(seed: u64, ops: &[Op], holders: &Holders) -> Option<String> {
    let mut texts = [TEXTS[0].to_string(), TEXTS[1].to_string()];
    for op in ops {
        let Op::Land { slot, cuts } = op;
        let valid = cuts.iter().all(|cut| {
            cut.end <= texts[*slot].len()
                && texts[*slot].is_char_boundary(cut.start)
                && texts[*slot].is_char_boundary(cut.end)
        });
        if !valid {
            return None;
        }
        texts[*slot] = rows_through(0, cuts, &texts[*slot]).1;
    }
    run(seed, ops, holders)
}

#[test]
fn random_holders_follow_random_edits_like_the_reference() {
    let seeds: Vec<u64> = match std::env::var("STROP_HOLDER_SEEDS")
        .ok()
        .and_then(|count| count.parse::<u64>().ok())
    {
        Some(count) => (1..=count).collect(),
        None => vec![1, 2, 3, 7, 42, 99, 1337, 2024, 31337, 65537],
    };
    for seed in seeds {
        let (holders, ops) = generate(seed, 40);
        if let Some(message) = run(seed, &ops, &holders) {
            let minimal = shrink(seed, &holders, &ops);
            panic!(
                "holders diverged from the reference (seed {seed}): {message}\n\
                 holders: {holders:?}\nminimal ops: {minimal:?}"
            );
        }
    }
}
