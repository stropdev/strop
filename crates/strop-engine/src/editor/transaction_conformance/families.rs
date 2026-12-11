use super::*;
use crate::editor::transact::take_settled;
use strop_core::id::DocumentId;

// ---- the family stream: every edit family through the real key path -------------
//
// Typing, operators, ex commands and service edits all end in `Editor::transact`
// (`apply` for a batch). The spine oracle drives `transact` directly; this one drives
// the families that reach it, by the keys a user presses, and holds each to the same
// contract from outside:
//
//   * a script that edits moves the revision up and never down;
//   * the journal it appended, replayed on the text before, is the text after
//     (`editmap` is the model, not the family's own arithmetic);
//   * undoing everything the script did gives back the text before, and redoing it
//     gives back the text after.
//
// A script is notation text (`strop_core::frontend_input::notation`), so a family adds
// scripts, not code. Edits are built through `batch` below: the one place that names
// the shape of a change, so a change of `Change::Batch` touches one line here.

/// The edit families of #497 step 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Family {
    Typing,
    Operator,
    Ex,
    Service,
}

/// One step of a stream: a script of keys of one family, run on the open document.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct FamilyOp {
    pub(super) family: Family,
    pub(super) script: usize,
}

const TYPING: [&str; 4] = ["ihello<Esc>", "Aé<Esc>", "ox<CR>y<Esc>", "cwγ<Esc>"];
const OPERATOR: [&str; 5] = ["dw", "dd", "yyp", "ciwx<Esc>", "3x"];
const EX: [&str; 4] = [":s/a/b/g<CR>", ":%s/l/L/g<CR>", ":2d<CR>", ":1,2j<CR>"];

/// A service edit: a batch delivered the way a worker ticket delivers one.
fn batch(anchors: &[(usize, usize)], snippets: &[usize]) -> Vec<Replacement> {
    resolve(anchors, snippets)
}

fn scripts(family: Family) -> &'static [&'static str] {
    match family {
        Family::Typing => &TYPING,
        Family::Operator => &OPERATOR,
        Family::Ex => &EX,
        // service edits are not key scripts; `run_family_stream` delivers `batch`
        Family::Service => &[],
    }
}

pub(super) fn gen_family_stream(seed: u64, ops: usize) -> Vec<FamilyOp> {
    let mut rng = Rng(seed | 1);
    (0..ops)
        .map(|_| {
            let family = [
                Family::Typing,
                Family::Operator,
                Family::Ex,
                Family::Service,
            ][rng.below(4)];
            let n = scripts(family).len();
            FamilyOp {
                family,
                script: if n == 0 { 0 } else { rng.below(n) },
            }
        })
        .collect()
}

/// One journal entry as a plain replacement: `(start, old_end, inserted)`.
type Entry = (usize, usize, String);

/// The journal entries the transactions since the last call published for `doc`: the ONE
/// place this oracle reads the journal. A transaction hands its journal out in `Committed`;
/// a key script runs several, so the test-only settle log stands in for the ones it drops.
/// `None` when nothing landed, or an entry's inserted bytes are not in history (a history move).
fn journal_since(e: &Editor, doc: DocumentId) -> Option<Vec<Entry>> {
    let buf = e.doc(doc).buf();
    let landed: Vec<_> = take_settled()
        .into_iter()
        .filter(|(id, _)| *id == doc)
        .flat_map(|(_, changes)| changes)
        .collect();
    if landed.is_empty() {
        return None;
    }
    landed
        .iter()
        .map(|change| {
            let (start, old_end, _) = change.extent();
            Some((start, old_end, buf.inserted_text(change)?.to_string()))
        })
        .collect()
}

/// The journal's own claim: entries apply in order, each in the coordinates the text had
/// when it landed (a batch lands right to left, so its entries keep pre-edit coordinates).
fn replay(before: &str, entries: &[Entry]) -> Result<String, String> {
    let mut text = before.to_string();
    for (start, old_end, inserted) in entries {
        must!(
            *start <= *old_end
                && *old_end <= text.len()
                && text.is_char_boundary(*start)
                && text.is_char_boundary(*old_end),
            "a journal entry {start}..{old_end} does not fit a text of {} bytes",
            text.len()
        );
        text.replace_range(start..old_end, inserted);
    }
    Ok(text)
}

/// Run a stream on `TEXTS[seed % 3]`; the first divergence from the contract above.
pub(super) fn run_family_stream(seed: u64, ops: &[FamilyOp]) -> Result<(), String> {
    run_family_stream_skewed(seed, ops, |_| {}).map_or(Ok(()), Err)
}

/// `run_family_stream` against a model skewed by `skew` (it may change the text the undo
/// round trip expects back): the first divergence, if the oracle can see the skew.
pub(super) fn run_family_stream_skewed(
    seed: u64,
    ops: &[FamilyOp],
    mut skew: impl FnMut(&mut String),
) -> Option<String> {
    let run = |e: &mut Editor, skew: &mut dyn FnMut(&mut String)| -> Result<(), String> {
        let doc = e.current();
        for (i, op) in ops.iter().enumerate() {
            let before = e.buf().text().to_string();
            let revision = e.buf().revision();
            let depth = e.buf().history().depth();
            let _ = take_settled();
            match op.family {
                Family::Service => {
                    let end = before.len().min(1);
                    if boundary(&before, end) {
                        let edits = batch(&[(0, end)], &[1]);
                        e.apply(doc, revision, edits, false)
                            .map_err(|error| format!("op {i}: service edit refused: {error:?}"))?;
                    }
                }
                family => e.feed_text(scripts(family)[op.script]),
            }
            let after = e.buf().text().to_string();
            must!(
                e.buf().revision() >= revision,
                "op {i} ({:?}): the revision went backwards",
                op.family
            );
            // the journal replayed on the text before is the text after
            if let Some(entries) = journal_since(e, doc) {
                let replayed = replay(&before, &entries)?;
                must!(
                    replayed == after,
                    "op {i} ({:?} script {}): the journal replays to {replayed:?}, the editor holds {after:?}",
                    op.family,
                    op.script
                );
            }
            // undoing what the script did restores the text before; redoing it, the text after
            let units = e.buf().history().depth().saturating_sub(depth);
            if units > 0 {
                for _ in 0..units {
                    e.feed_text("u");
                }
                let mut expected = before.clone();
                skew(&mut expected);
                must!(
                    *e.buf().text() == expected.as_str(),
                    "op {i} ({:?} script {}): undoing {units} unit(s) leaves {:?}, not {before:?}",
                    op.family,
                    op.script,
                    e.buf().text().to_string()
                );
                for _ in 0..units {
                    e.feed_text("<C-r>");
                }
                must!(
                    *e.buf().text() == after.as_str(),
                    "op {i} ({:?} script {}): redoing {units} unit(s) leaves {:?}, not {after:?}",
                    op.family,
                    op.script,
                    e.buf().text().to_string()
                );
            }
        }
        Ok(())
    };
    let mut e = Editor::new(Buffer::from_text(TEXTS[(seed % 3) as usize]));
    run(&mut e, &mut skew).err()
}

/// The replay leg can fail: the journal of a two-replacement batch (landed right to left)
/// rebuilds the text after, and the same journal skewed by a byte, or missing an entry,
/// does not. This one runs on a journal written by hand, so it names the replay's own claim.
#[test]
fn the_journal_replay_catches_a_skewed_journal() {
    let before = "alpha beta gamma";
    let landed: Vec<Entry> = vec![(11, 16, "G".into()), (0, 5, "A".into())];
    assert_eq!(replay(before, &landed).as_deref(), Ok("A beta G"));
    let mut shifted = landed.clone();
    shifted[1].1 += 1;
    assert_ne!(replay(before, &shifted).as_deref(), Ok("A beta G"));
    let dropped = &landed[..1];
    assert_ne!(replay(before, dropped).as_deref(), Ok("A beta G"));
    // an entry past the end is refused, not clamped
    assert!(replay(before, &[(0, 99, String::new())]).is_err());
}

/// The replay leg is live: a key script's real journal reaches the oracle and rebuilds the
/// text the script left.
#[test]
fn a_key_scripts_real_journal_replays_to_the_text_it_left() {
    for family in [Family::Typing, Family::Operator, Family::Ex] {
        let mut live = 0;
        for script in 0..scripts(family).len() {
            let mut e = Editor::new(Buffer::from_text(TEXTS[0]));
            let doc = e.current();
            let before = e.buf().text().to_string();
            let _ = take_settled();
            e.feed_text(scripts(family)[script]);
            if let Some(entries) = journal_since(&e, doc) {
                live += 1;
                assert_eq!(
                    replay(&before, &entries).as_deref(),
                    Ok(e.buf().text().to_string().as_str()),
                    "{family:?} script {script}"
                );
            }
        }
        assert!(
            live > 0,
            "{family:?}: no script reached the oracle with a journal"
        );
    }
}
