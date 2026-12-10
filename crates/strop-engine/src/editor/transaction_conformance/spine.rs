use super::*;
use super::batch::Base;
use crate::editor::transact::{Change, EditIntent, Origin, Travel};

// ---- the spine stream: `Editor::transact` against a String and two stacks ------
//
// The reference model is a plain `String`, a revision counter the real editor
// is read back into after every landed change (a history move publishes one
// entry per undone edit, so its delta is the editor's to say), an undo stack
// of the texts before each batch, and a redo stack. Every batch is its own undo
// unit (`undo_open: false`); grouping is the batch oracle's.
//
// TODO(#497): `Origin::Generated` and a generated `Change` arm, when the
// edit-spine agent's branch (the step after `spine/497-travel`) lands.
// `Travel::Jump` waits for a model of the undo tree.

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum SpineOp {
    Batch {
        base: Base,
        anchors: Vec<(usize, usize)>,
        snippets: Vec<usize>,
    },
    Undo {
        base: Base,
    },
    Redo {
        base: Base,
    },
    /// A batch asked for under `Origin::History`.
    BatchAsHistory,
    /// A history move asked for under `Origin::User`.
    TravelAsUser,
}

#[derive(Default)]
struct SpineModel {
    text: String,
    revision: u64,
    undo: Vec<String>,
    redo: Vec<String>,
}

fn step_spine(
    op: &SpineOp,
    model: &mut SpineModel,
    mut editor: Option<(&mut Editor, DocumentId)>,
) -> Result<(), String> {
    let before = model.text.clone();
    let before_revision = model.revision;
    let current = BufferRevision::new(model.revision);
    // What the editor says now, to compare a refused change against.
    let observe = |editor: &Option<(&mut Editor, DocumentId)>| {
        editor.as_ref().map(|(editor, document)| {
            let buf = &editor.doc(*document).buf;
            (
                buf.text().to_string(),
                buf.revision().get(),
                buf.changes().len(),
            )
        })
    };
    let seen = observe(&editor);
    let refused = |editor: &Option<(&mut Editor, DocumentId)>| -> Result<(), String> {
        must!(
            observe(editor) == seen,
            "a refused change left a mark on the document"
        );
        Ok(())
    };
    match op {
        SpineOp::Batch {
            base,
            anchors,
            snippets,
        } => {
            let edits = resolve(anchors, snippets);
            let base = base.concrete(model.revision);
            let expected = expect_batch(&before, model.revision, base, &edits, false);
            if let Some((editor, document)) = editor.as_mut() {
                let changes = ChangeSet {
                    edits,
                    undo_open: false,
                };
                let got = editor.transact(
                    *document,
                    BufferRevision::new(base),
                    Change::Batch(changes, EditIntent::Plain),
                    Origin::User,
                );
                match (&expected, got) {
                    (Ok(prediction), Ok(committed)) => {
                        let buf = &editor.doc(*document).buf;
                        must!(
                            buf.text().to_string() == prediction.text,
                            "batch text differs from the model"
                        );
                        must!(
                            committed.revision.get() == buf.revision().get()
                                && buf.revision().get() == model.revision + prediction.delta,
                            "revision {} after a batch of {} publications from {}",
                            buf.revision().get(),
                            prediction.delta,
                            model.revision
                        );
                        must!(committed.moved.is_none(), "a batch reported a history move");
                    }
                    (Err(want), Err(ApplyError::Edit(got))) => {
                        must!(&got == want, "refused with {got:?}, expected {want:?}");
                        refused(&Some((&mut **editor, *document)))?;
                    }
                    (want, got) => {
                        return Err(format!("model {:?} but the editor {got:?}", want.is_ok()));
                    }
                }
            }
            if let Ok(prediction) = expected {
                if prediction.delta > 0 {
                    model.undo.push(before);
                    model.redo.clear();
                }
                model.text = prediction.text;
                model.revision += prediction.delta;
            }
            // the editor, not the model, counts a landed batch's revisions
            if let Some(seen) = observe(&editor) {
                model.revision = seen.1;
            }
        }
        SpineOp::Undo { base } | SpineOp::Redo { base } => {
            let undo = matches!(op, SpineOp::Undo { .. });
            let base = base.concrete(model.revision);
            if let Some((editor, document)) = editor.as_mut() {
                let travel = if undo { Travel::Undo } else { Travel::Redo };
                let got = editor.transact(
                    *document,
                    BufferRevision::new(base),
                    Change::Travel(travel),
                    Origin::History,
                );
                if base != model.revision {
                    must!(
                        matches!(got, Err(ApplyError::Edit(EditError::StaleRevision { .. }))),
                        "a stale base for a history move was not refused: {got:?}"
                    );
                    refused(&Some((&mut **editor, *document)))?;
                } else {
                    let committed = got.map_err(|error| format!("travel refused: {error}"))?;
                    let stack = if undo {
                        &mut model.undo
                    } else {
                        &mut model.redo
                    };
                    let other_text = stack.pop();
                    let buf = &editor.doc(*document).buf;
                    match &other_text {
                        Some(want) => {
                            must!(
                                buf.text().to_string() == *want,
                                "{} did not restore the model's text",
                                if undo { "undo" } else { "redo" }
                            );
                            must!(
                                committed.moved.is_some(),
                                "a move that changed text said nothing"
                            );
                            must!(
                                buf.revision().get() > model.revision,
                                "a history move did not advance the revision"
                            );
                        }
                        None => {
                            must!(
                                buf.text().to_string() == before,
                                "a move at the end of history changed the text"
                            );
                            must!(
                                committed.moved.is_none(),
                                "a move at the end of history moved"
                            );
                            must!(
                                buf.revision().get() == model.revision,
                                "a move at the end of history published"
                            );
                        }
                    }
                    if let Some(want) = other_text {
                        let to = if undo {
                            &mut model.redo
                        } else {
                            &mut model.undo
                        };
                        to.push(before);
                        model.text = want;
                    }
                    model.revision = buf.revision().get();
                }
            } else if base == model.revision {
                let stack = if undo {
                    &mut model.undo
                } else {
                    &mut model.redo
                };
                if let Some(want) = stack.pop() {
                    let to = if undo {
                        &mut model.redo
                    } else {
                        &mut model.undo
                    };
                    to.push(before);
                    model.text = want;
                    model.revision += 1;
                }
            }
        }
        SpineOp::BatchAsHistory | SpineOp::TravelAsUser => {
            if let Some((editor, document)) = editor.as_mut() {
                let (change, origin) = if matches!(op, SpineOp::BatchAsHistory) {
                    let edits = resolve(&[(0, 0)], &[1]);
                    (
                        Change::Batch(
                            ChangeSet {
                                edits,
                                undo_open: false,
                            },
                            EditIntent::Plain,
                        ),
                        Origin::History,
                    )
                } else {
                    (Change::Travel(Travel::Undo), Origin::User)
                };
                let got = editor.transact(*document, current, change, origin);
                must!(
                    matches!(got, Err(ApplyError::Origin)),
                    "a mismatched origin was not refused as Origin: {got:?}"
                );
                refused(&Some((&mut **editor, *document)))?;
            }
        }
    }
    let _ = before_revision;
    Ok(())
}

pub(super) fn gen_spine_stream(seed: u64, steps: usize) -> Vec<SpineOp> {
    let mut rng = Rng(seed);
    let text = TEXTS[(seed % TEXTS.len() as u64) as usize];
    let mut model = SpineModel {
        text: text.to_string(),
        ..SpineModel::default()
    };
    let mut ops = Vec::new();
    while ops.len() < steps {
        let roll = rng.below(100);
        let base = if rng.below(100) < 80 {
            Base::Current
        } else if model.revision > 0 && rng.below(2) == 0 {
            Base::Behind
        } else {
            Base::Ahead
        };
        let op = if roll < 50 {
            let count = rng.below(3) + 1;
            let mut anchors = Vec::new();
            let mut snippets = Vec::new();
            for _ in 0..count {
                let a = rng.below(model.text.len() + 1);
                let b = (a + rng.below(3)).min(model.text.len());
                anchors.push((a, b));
                snippets.push(rng.below(SNIPPETS.len()));
            }
            SpineOp::Batch {
                base,
                anchors,
                snippets,
            }
        } else if roll < 70 {
            SpineOp::Undo { base }
        } else if roll < 88 {
            SpineOp::Redo { base }
        } else if roll < 94 {
            SpineOp::BatchAsHistory
        } else {
            SpineOp::TravelAsUser
        };
        step_spine(&op, &mut model, None).expect("generator model diverged from itself");
        ops.push(op);
    }
    ops
}

pub(super) fn run_spine_stream(seed: u64, ops: &[SpineOp]) -> Option<String> {
    let text = TEXTS[(seed % TEXTS.len() as u64) as usize];
    let mut editor = Editor::new(Buffer::from_text(text));
    let document = editor.current();
    let mut model = SpineModel {
        text: text.to_string(),
        ..SpineModel::default()
    };
    for (index, op) in ops.iter().enumerate() {
        if let Err(message) = step_spine(op, &mut model, Some((&mut editor, document))) {
            return Some(format!("op {index} {op:?}: {message}"));
        }
    }
    None
}
