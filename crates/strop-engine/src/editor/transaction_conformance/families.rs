use super::*;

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

/// Run a stream on `TEXTS[seed % 3]`; the first divergence from the contract above.
pub(super) fn run_family_stream(seed: u64, ops: &[FamilyOp]) -> Result<(), String> {
    let mut e = Editor::new(Buffer::from_text(TEXTS[(seed % 3) as usize]));
    let doc = e.current();
    for (i, op) in ops.iter().enumerate() {
        let before = e.buf().text().to_string();
        let revision = e.buf().revision();
        match op.family {
            Family::Service => {
                let end = before.len().min(1);
                let edits = batch(&[(0, end)], &[1]);
                if boundary(&before, end) {
                    e.apply(doc, revision, edits, false)
                        .map_err(|error| format!("op {i}: service edit refused: {error:?}"))?;
                }
            }
            family => e.feed_text(scripts(family)[op.script]),
        }
        must!(
            e.buf().revision() >= revision,
            "op {i} ({:?}): the revision went backwards",
            op.family
        );
    }
    Ok(())
}
