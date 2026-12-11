use super::batch::Base;
use super::*;
use crate::editor::transact::{Change, EditIntent, Origin, Travel};

// ---- the spine stream: `Editor::transact` against a String and two stacks ------
//
// The reference model is a plain `String`, a revision counter the real editor
// is read back into after every landed change (a history move publishes one
// entry per undone edit, so its delta is the editor's to say), and the undo
// tree: a node per landed batch holding the text it left, its parent, and the
// child a redo goes to; one node is current. Every batch is its own undo unit
// (`undo_open: false`); grouping is the batch oracle's.
//
// An editor-owned change (`Origin::Generated` batch, `Change::Snapshot` under `Generated` or
// `Reload`) records no undo step and the callers drop the history after it: the model starts
// a fresh tree on the new text, the revision carrying on.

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
    /// Restore the node with this index in the undo tree (`to` may name none).
    Jump {
        base: Base,
        to: usize,
    },
    /// A batch the editor owns: no history entry; the history is forgotten after it.
    Generate {
        base: Base,
        anchors: Vec<(usize, usize)>,
        snippets: Vec<usize>,
    },
    /// A whole new text (`TEXTS[text]`), published once with the identity map.
    Snapshot {
        base: Base,
        text: usize,
        reload: bool,
    },
    /// A snapshot asked for under `Origin::User`.
    SnapshotAsUser,
    /// A batch asked for under `Origin::History`.
    BatchAsHistory,
    /// A history move asked for under `Origin::User`.
    TravelAsUser,
}

struct Node {
    parent: usize,
    text: String,
    last_child: Option<usize>,
}

struct SpineModel {
    text: String,
    revision: u64,
    nodes: Vec<Node>,
    current: usize,
}

impl SpineModel {
    fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            revision: 0,
            nodes: vec![Node {
                parent: 0,
                text: text.to_string(),
                last_child: None,
            }],
            current: 0,
        }
    }
    fn land(&mut self, text: String) {
        self.nodes.push(Node {
            parent: self.current,
            text,
            last_child: None,
        });
        let at = self.nodes.len() - 1;
        self.nodes[self.current].last_child = Some(at);
        self.current = at;
    }
    fn ancestors(&self, mut at: usize) -> Vec<usize> {
        let mut path = vec![at];
        while at != 0 {
            at = self.nodes[at].parent;
            path.push(at);
        }
        path
    }
    /// The move to `to`, as the tree does it: the node moved to, or `None` when it names none.
    /// `last_child` points along both legs of the walk through the fork.
    fn go(&mut self, to: usize) -> Option<usize> {
        if to >= self.nodes.len() {
            return None;
        }
        let from = self.ancestors(self.current);
        let mut up = Vec::new();
        let mut at = to;
        while !from.contains(&at) {
            up.push(at);
            at = self.nodes[at].parent;
        }
        let fork = at;
        let mut at = self.current;
        while at != fork {
            let parent = self.nodes[at].parent;
            self.nodes[parent].last_child = Some(at);
            at = parent;
        }
        let mut parent = fork;
        for &node in up.iter().rev() {
            self.nodes[parent].last_child = Some(node);
            parent = node;
        }
        self.current = to;
        self.text = self.nodes[to].text.clone();
        Some(to)
    }
    /// The node a history move lands on, if it moves.
    fn target(&self, op: &SpineOp) -> Option<usize> {
        match op {
            SpineOp::Undo { .. } => (self.current != 0).then(|| self.nodes[self.current].parent),
            SpineOp::Redo { .. } => self.nodes[self.current].last_child,
            SpineOp::Jump { to, .. } => (*to < self.nodes.len()).then_some(*to),
            _ => None,
        }
    }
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
            let buf = &editor.doc(*document).buf();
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
                let doc = *document;
                let service = anchors.len() % 2 != 0;
                let got = editor.step(doc, |editor, step| {
                    editor.transact(
                        doc,
                        BufferRevision::new(base),
                        Change::Batch(changes, EditIntent::Plain),
                        // a service's batch is recorded like a user's
                        if service {
                            Origin::Service(step)
                        } else {
                            Origin::User(step)
                        },
                    )
                });
                match (&expected, got) {
                    (Ok(prediction), Ok(committed)) => {
                        let buf = &editor.doc(*document).buf();
                        must!(
                            *buf.text() == prediction.text.as_str(),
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
                    (Err(want), Err(TransactError::Edit(got))) => {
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
                    model.land(prediction.text.clone());
                }
                model.text = prediction.text;
                model.revision += prediction.delta;
            }
            // the editor, not the model, counts a landed batch's revisions
            if let Some(seen) = observe(&editor) {
                model.revision = seen.1;
            }
        }
        SpineOp::Undo { base } | SpineOp::Redo { base } | SpineOp::Jump { base, .. } => {
            let base = base.concrete(model.revision);
            let target = model.target(op);
            if let Some((editor, document)) = editor.as_mut() {
                let travel = match op {
                    SpineOp::Undo { .. } => Travel::Undo,
                    SpineOp::Redo { .. } => Travel::Redo,
                    SpineOp::Jump { to, .. } => Travel::Jump(*to),
                    _ => unreachable!("matched above"),
                };
                let got = editor.transact(
                    *document,
                    BufferRevision::new(base),
                    Change::Travel(travel),
                    Origin::History,
                );
                if base != model.revision {
                    must!(
                        matches!(
                            got,
                            Err(TransactError::Edit(EditError::StaleRevision { .. }))
                        ),
                        "a stale base for a history move was not refused: {got:?}"
                    );
                    refused(&Some((&mut **editor, *document)))?;
                } else {
                    let committed = got.map_err(|error| format!("travel refused: {error}"))?;
                    let buf = &editor.doc(*document).buf();
                    let moves = target.is_some_and(|node| node != model.current);
                    let want = target.map_or(&model.text, |node| &model.nodes[node].text);
                    must!(
                        *buf.text() == want.as_str(),
                        "{op:?} did not leave the model's text"
                    );
                    if moves {
                        must!(
                            buf.revision().get() > model.revision,
                            "a history move did not advance the revision"
                        );
                        if !matches!(op, SpineOp::Jump { .. }) {
                            must!(
                                committed.moved.is_some(),
                                "a move that changed text said nothing"
                            );
                        }
                    } else {
                        must!(
                            buf.revision().get() == model.revision,
                            "a move that stays published"
                        );
                    }
                }
            }
            if base == model.revision {
                let was = model.current;
                if let Some(node) = target {
                    model.go(node);
                }
                if let Some(seen) = observe(&editor) {
                    model.revision = seen.1;
                } else if model.current != was {
                    model.revision += 1;
                }
            }
        }
        SpineOp::Generate {
            base,
            anchors,
            snippets,
        } => {
            let edits = resolve(anchors, snippets);
            let base = base.concrete(model.revision);
            let expected = expect_batch(&before, model.revision, base, &edits, false);
            if let Some((editor, document)) = editor.as_mut() {
                let dirty = editor.doc(*document).buf().is_dirty();
                let got = editor.transact(
                    *document,
                    BufferRevision::new(base),
                    Change::Batch(
                        ChangeSet {
                            edits,
                            undo_open: false,
                        },
                        EditIntent::Plain,
                    ),
                    Origin::Generated,
                );
                match (&expected, got) {
                    (Ok(prediction), Ok(_)) => {
                        let buf = &editor.doc(*document).buf();
                        must!(
                            *buf.text() == prediction.text.as_str(),
                            "generated text differs from the model"
                        );
                        must!(
                            buf.revision().get() == model.revision + prediction.delta,
                            "revision {} after a generated batch of {} from {}",
                            buf.revision().get(),
                            prediction.delta,
                            model.revision
                        );
                        must!(
                            buf.is_dirty() == dirty,
                            "a generated batch changed the dirty flag"
                        );
                        editor.doc_mut(*document).test_buf_mut().forget_history();
                    }
                    (Err(want), Err(TransactError::Edit(got))) => {
                        must!(&got == want, "refused with {got:?}, expected {want:?}");
                        refused(&Some((&mut **editor, *document)))?;
                    }
                    (want, got) => {
                        return Err(format!("model {:?} but the editor {got:?}", want.is_ok()));
                    }
                }
            }
            if let Ok(prediction) = expected {
                let revision = model.revision + prediction.delta;
                *model = SpineModel::new(&prediction.text);
                model.revision = revision;
            }
            if let Some(seen) = observe(&editor) {
                model.revision = seen.1;
            }
        }
        SpineOp::Snapshot { base, text, reload } => {
            let base = base.concrete(model.revision);
            let new = TEXTS[*text % TEXTS.len()];
            if let Some((editor, document)) = editor.as_mut() {
                let origin = if *reload {
                    Origin::Reload
                } else {
                    Origin::Generated
                };
                let got = editor.transact(
                    *document,
                    BufferRevision::new(base),
                    Change::Snapshot {
                        text: ropey::Rope::from_str(new),
                        map: strop_core::SnapshotMap::SameLine,
                    },
                    origin,
                );
                if base != model.revision {
                    must!(
                        matches!(
                            got,
                            Err(TransactError::Edit(EditError::StaleRevision { .. }))
                        ),
                        "a stale base for a snapshot was not refused: {got:?}"
                    );
                    refused(&Some((&mut **editor, *document)))?;
                } else {
                    got.map_err(|error| format!("snapshot refused: {error}"))?;
                    let buf = &editor.doc(*document).buf();
                    must!(*buf.text() == new, "snapshot text differs");
                    must!(
                        buf.revision().get() == model.revision + 1,
                        "a snapshot published {} revisions",
                        buf.revision().get() - model.revision
                    );
                    must!(!buf.history().can_undo(), "a snapshot left history behind");
                }
            }
            if base == model.revision {
                let revision = model.revision + 1;
                *model = SpineModel::new(new);
                model.revision = revision;
            }
            if let Some(seen) = observe(&editor) {
                model.revision = seen.1;
            }
        }
        SpineOp::SnapshotAsUser => {
            if let Some((editor, document)) = editor.as_mut() {
                let doc = *document;
                let got = editor.step(doc, |editor, step| {
                    editor.transact(
                        doc,
                        current,
                        Change::Snapshot {
                            text: ropey::Rope::from_str("x\n"),
                            map: strop_core::SnapshotMap::SameLine,
                        },
                        Origin::User(step),
                    )
                });
                must!(
                    matches!(got, Err(TransactError::Origin)),
                    "a snapshot under User was not refused as Origin: {got:?}"
                );
                refused(&Some((&mut **editor, *document)))?;
            }
        }
        SpineOp::BatchAsHistory | SpineOp::TravelAsUser => {
            if let Some((editor, document)) = editor.as_mut() {
                let doc = *document;
                let as_history = matches!(op, SpineOp::BatchAsHistory);
                let got = editor.step(doc, |editor, step| {
                    let (change, origin) = if as_history {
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
                        (Change::Travel(Travel::Undo), Origin::User(step))
                    };
                    editor.transact(doc, current, change, origin)
                });
                must!(
                    matches!(got, Err(TransactError::Origin)),
                    "a mismatched origin was not refused as Origin: {got:?}"
                );
                refused(&Some((&mut **editor, *document)))?;
            }
        }
    }
    let _ = before_revision;
    // HIST-1 and HIST-3 after every operation, refused or not: the tree is well formed, every
    // revision's undo edits invert its redo edits, and the position's text is the buffer's.
    if let Some((editor, document)) = editor {
        let buf = &editor.doc(document).buf();
        buf.history()
            .validate_for(buf.text())
            .map_err(|error| format!("the history is not valid for its text: {error}"))?;
    }
    Ok(())
}

pub(super) fn gen_spine_stream(seed: u64, steps: usize) -> Vec<SpineOp> {
    let mut rng = Rng(seed);
    let text = TEXTS[(seed % TEXTS.len() as u64) as usize];
    let mut model = SpineModel::new(text);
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
        // after a jump, a redo often follows: it follows the pointers the jump left
        let after_jump = matches!(ops.last(), Some(SpineOp::Jump { .. })) && rng.below(100) < 40;
        let op = if after_jump {
            SpineOp::Redo {
                base: Base::Current,
            }
        } else if roll < 50 {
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
        } else if roll < 62 {
            SpineOp::Undo { base }
        } else if roll < 74 {
            SpineOp::Redo { base }
        } else if roll < 86 {
            SpineOp::Jump {
                base,
                to: rng.below(model.nodes.len() + 1),
            }
        } else if roll < 91 {
            let a = rng.below(model.text.len() + 1);
            let b = (a + rng.below(3)).min(model.text.len());
            SpineOp::Generate {
                base,
                anchors: vec![(a, b)],
                snippets: vec![rng.below(SNIPPETS.len())],
            }
        } else if roll < 94 {
            SpineOp::Snapshot {
                base,
                text: rng.below(TEXTS.len()),
                reload: rng.below(2) == 0,
            }
        } else if roll < 96 {
            SpineOp::SnapshotAsUser
        } else if roll < 98 {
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
    run_spine_stream_skewed(seed, ops, |_| {})
}

/// The runner with the model's belief tampered with after every step: the oracle's own check
/// that it can fail. `skew` gets the model's revision.
pub(super) fn run_spine_stream_skewed(
    seed: u64,
    ops: &[SpineOp],
    mut skew: impl FnMut(&mut u64),
) -> Option<String> {
    let text = TEXTS[(seed % TEXTS.len() as u64) as usize];
    let mut editor = Editor::new(Buffer::from_text(text));
    let document = editor.current();
    let mut model = SpineModel::new(text);
    for (index, op) in ops.iter().enumerate() {
        if let Err(message) = step_spine(op, &mut model, Some((&mut editor, document))) {
            return Some(format!("op {index} {op:?}: {message}"));
        }
        skew(&mut model.revision);
    }
    None
}

/// The `history.rs` mutant that drops the undo leg's `last_child` update in `ops_to` survives this
/// test, and it is equivalent: every move keeps the invariant that each ancestor of the current
/// node points at the child on the path to it (a landing sets its parent's, undo sets the parent's,
/// redo follows the pointer, the redo leg of a jump sets the pointers it passes), so the undo leg
/// only writes what is already there.
///
/// `u`, edit, a jump to an ancestor, then redo: redo follows the child the jump left behind, on
/// both branches of the tree (nodes 0 root, 1 and 2 on one branch, 3 and 4 on the other).
pub(super) fn branch_jump_redo_ops() -> Vec<SpineOp> {
    let edit = |at: usize| SpineOp::Batch {
        base: Base::Current,
        anchors: vec![(at, at)],
        snippets: vec![1],
    };
    let current = Base::Current;
    vec![
        edit(0),
        edit(0),
        SpineOp::Undo { base: current },
        edit(1),
        edit(1),
        SpineOp::Jump {
            base: current,
            to: 1,
        },
        SpineOp::Redo { base: current },
        SpineOp::Jump {
            base: current,
            to: 2,
        },
        SpineOp::Jump {
            base: current,
            to: 0,
        },
        SpineOp::Redo { base: current },
        SpineOp::Redo { base: current },
        SpineOp::Redo { base: current },
    ]
}

/// What a generated spine stream reaches, so that a generator change cannot quietly stop
/// reaching the cases `EDIT-6` to `EDIT-8` and `HIST-2` to `HIST-5` are about.
#[derive(Default, Debug)]
pub(super) struct Reached {
    /// batches accepted with two or more effective replacements
    pub multi_batches: usize,
    /// undo, redo and jump that moved the position or the text
    pub undos: usize,
    pub redos: usize,
    pub jumps: usize,
}

pub(super) fn reached(seed: u64, ops: &[SpineOp]) -> Reached {
    let text = TEXTS[(seed % TEXTS.len() as u64) as usize];
    let mut model = SpineModel::new(text);
    let mut reached = Reached::default();
    for op in ops {
        let (current, before) = (model.current, model.text.clone());
        if let SpineOp::Batch {
            base,
            anchors,
            snippets,
        } = op
        {
            let edits = resolve(anchors, snippets);
            let accepted = expect_batch(
                &model.text,
                model.revision,
                base.concrete(model.revision),
                &edits,
                false,
            );
            reached.multi_batches += usize::from(accepted.is_ok_and(|p| p.entries.len() >= 2));
        }
        step_spine(op, &mut model, None).expect("the model steps");
        let moved = usize::from(model.current != current || model.text != before);
        match op {
            SpineOp::Undo { .. } => reached.undos += moved,
            SpineOp::Redo { .. } => reached.redos += moved,
            SpineOp::Jump { .. } => reached.jumps += moved,
            _ => {}
        }
    }
    reached
}
