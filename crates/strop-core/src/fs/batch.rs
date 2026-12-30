//! Owned namespace dispatch and dependency ordering (pure orchestration, #500).
//! Every generated parent is a visible prepared step; nothing executes until its
//! complete plan is approved. The admitted [`StepKernel`] supplies only per-step
//! effects for its single namespace, so no local/remote policy twin can drift.

use crate::fs::Environment;
use crate::worker::CancelToken;
use crate::workspace::operation::*;
use crate::workspace::{EntryKind, Filesystem, ResourceLocation};

/// One admitted namespace's step executor. Constructing one admits a context;
/// the orchestration re-checks that every step stays inside it.
pub trait StepKernel {
    /// The single namespace this kernel may touch.
    fn namespace(&self) -> Filesystem;
    fn prepare_one(
        &self,
        intent: &OperationIntent,
        allow_occupied: bool,
        environment: &Environment,
        token: &CancelToken,
    ) -> Result<PreparedOperation, FsFailure>;
    fn execute_one(
        &self,
        operation: &PreparedOperation,
        contents: Option<&ropey::Rope>,
        receipts: &[StepReceipt],
        token: &CancelToken,
    ) -> StepOutcome;
    fn verify_one(
        &self,
        receipt: &StepReceipt,
        token: &CancelToken,
    ) -> Result<VerifiedOutcome, FsFailure>;
}

pub const STEP_LIMIT: usize = 512;
const PARENT_LIMIT: usize = 128;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PreparedBatch {
    pub steps: Vec<PreparedOperation>,
    pub refused: Vec<OperationRefusal>,
}

fn prepare_one(
    kernel: &dyn StepKernel,
    intent: &OperationIntent,
    allow_occupied: bool,
    environment: &Environment,
    token: &CancelToken,
) -> Result<PreparedOperation, FsFailure> {
    let location = intent
        .location()
        .ok_or_else(|| FsFailure::new(FsFailureKind::InvalidPath, "operation has no resource"))?;
    if intent
        .source
        .iter()
        .chain(intent.destination.iter())
        .any(|other| other.filesystem != location.filesystem)
    {
        return Err(FsFailure::new(
            FsFailureKind::Unsupported,
            "cross-namespace transfers require a separate transfer contract",
        ));
    }
    if location.filesystem != kernel.namespace() {
        return Err(FsFailure::new(
            FsFailureKind::Unsupported,
            "step's namespace is not this kernel's admitted namespace",
        ));
    }
    kernel.prepare_one(intent, allow_occupied, environment, token)
}

pub fn prepare(
    kernel: &dyn StepKernel,
    intents: &[OperationIntent],
    environment: &Environment,
    token: &CancelToken,
) -> Result<PreparedBatch, FsFailure> {
    let mut result = PreparedBatch {
        steps: Vec::new(),
        refused: Vec::new(),
    };
    if intents.len() > STEP_LIMIT {
        return Err(FsFailure::new(
            FsFailureKind::Incomplete,
            "operation batch exceeds the 512-step bound",
        ));
    }
    for intent in intents {
        match prepare_one(kernel, intent, true, environment, token) {
            Ok(operation) => result.steps.push(operation),
            Err(failure) => result.refused.push(OperationRefusal {
                intent: intent.clone(),
                failure,
            }),
        }
    }
    let mut index = 0;
    while index < result.steps.len() {
        let missing: Vec<_> = result.steps[index]
            .parents
            .iter()
            .filter(|parent| parent.value.is_none())
            .map(|parent| parent.location.clone())
            .collect();
        for parent in missing {
            if result.steps.iter().any(|step| {
                step.intent.kind == OperationKind::CreateDirectory
                    && step
                        .destination
                        .as_ref()
                        .is_some_and(|destination| destination.location == parent)
            }) {
                continue;
            }
            if result.steps.len() >= STEP_LIMIT || parent.path.components().count() > PARENT_LIMIT {
                refuse_all(
                    &mut result,
                    FsFailure::new(
                        FsFailureKind::Incomplete,
                        "reviewed parent chain exceeds the operation bound",
                    ),
                );
                return Ok(result);
            }
            let intent = OperationIntent {
                kind: OperationKind::CreateDirectory,
                source: None,
                destination: Some(parent),
                copy_version: CopyVersion::Stored,
                expected_content: None,
                store: None,
            };
            match prepare_one(kernel, &intent, false, environment, token) {
                Ok(parent) => result.steps.push(parent),
                Err(failure) => {
                    refuse_all(&mut result, failure);
                    return Ok(result);
                }
            }
        }
        index += 1;
    }
    if let Err(failure) = dependencies(&mut result.steps) {
        refuse_all(&mut result, failure);
    }
    Ok(result)
}

fn refuse_all(batch: &mut PreparedBatch, failure: FsFailure) {
    batch
        .refused
        .extend(batch.steps.drain(..).map(|operation| OperationRefusal {
            intent: operation.intent,
            failure: failure.clone(),
        }));
}

fn source(operation: &PreparedOperation) -> Option<&ResourceLocation> {
    operation.source.as_ref().map(|value| &value.location)
}

fn destination(operation: &PreparedOperation) -> Option<&ResourceLocation> {
    operation.destination.as_ref().map(|value| &value.location)
}

fn vacates(operation: &PreparedOperation) -> bool {
    matches!(
        operation.intent.kind,
        OperationKind::Rename
            | OperationKind::Trash
            | OperationKind::Remove
            | OperationKind::Restore
    )
}

fn conflict(detail: &str) -> FsFailure {
    FsFailure::new(FsFailureKind::Conflict, detail)
}

/// `child` reaches inside the directory `parent` operates on.
fn overlaps_directory(parent: &PreparedOperation, child: &PreparedOperation) -> bool {
    let Some(directory) = parent.source.as_ref().filter(|source| {
        source
            .value
            .as_ref()
            .is_some_and(|value| value.kind == EntryKind::Directory)
    }) else {
        return false;
    };
    child
        .source
        .iter()
        .chain(child.destination.iter())
        .any(|child| {
            child.location.filesystem == directory.location.filesystem
                && child.location.path != directory.location.path
                && child.location.path.starts_with(&directory.location.path)
        })
}

/// What no order of these two steps could make safe.
fn pair_conflict(step: &PreparedOperation, other: &PreparedOperation) -> Result<(), FsFailure> {
    if destination(step).is_some() && destination(step) == destination(other) {
        return Err(conflict("multiple steps own one destination"));
    }
    if source(step).is_some() && source(step) == source(other) && (vacates(step) || vacates(other))
    {
        return Err(conflict("multiple conflicting operations own one source"));
    }
    if overlaps_directory(step, other) || overlaps_directory(other, step) {
        return Err(conflict(
            "parent/child operation overlap requires separate reviews",
        ));
    }
    Ok(())
}

/// The steps `step` must follow: the ones creating its missing parents and
/// vacating its destination.
fn prerequisites(
    steps: &[PreparedOperation],
    step: &PreparedOperation,
) -> Result<Vec<usize>, FsFailure> {
    let mut edges = Vec::new();
    for parent in step.parents.iter().filter(|parent| parent.value.is_none()) {
        let dependency = steps
            .iter()
            .position(|other| {
                other.intent.kind == OperationKind::CreateDirectory
                    && destination(other) == Some(&parent.location)
            })
            .ok_or_else(|| conflict("missing parent has no reviewed creation step"))?;
        edges.push(dependency);
    }
    // A Store's occupied destination is governed by its own baseline
    // contract at effect time, never by a vacating earlier step.
    if step.intent.kind == OperationKind::Store {
        return Ok(edges);
    }
    if let Some(target) = step
        .destination
        .as_ref()
        .filter(|target| target.value.is_some())
    {
        let dependency = steps
            .iter()
            .position(|other| vacates(other) && source(other) == Some(&target.location))
            .ok_or_else(|| conflict("occupied destination is not vacated by this reviewed plan"))?;
        edges.push(dependency);
    }
    Ok(edges)
}

/// The steps' indexes with every prerequisite first.
fn ordered(edges: &[Vec<usize>]) -> Result<Vec<usize>, FsFailure> {
    let mut order = Vec::with_capacity(edges.len());
    let mut included = vec![false; edges.len()];
    while order.len() < edges.len() {
        let next = (0..edges.len()).find(|index| {
            !included[*index] && edges[*index].iter().all(|dependency| included[*dependency])
        });
        let Some(next) = next else {
            return Err(FsFailure::new(
                FsFailureKind::Unsupported,
                "cyclic rename graph requires a private recovery strategy; no steps applied",
            ));
        };
        included[next] = true;
        order.push(next);
    }
    Ok(order)
}

fn dependencies(steps: &mut Vec<PreparedOperation>) -> Result<(), FsFailure> {
    for (index, step) in steps.iter().enumerate() {
        for other in &steps[..index] {
            pair_conflict(step, other)?;
        }
    }
    let edges = steps
        .iter()
        .map(|step| prerequisites(steps, step))
        .collect::<Result<Vec<_>, _>>()?;
    let order = ordered(&edges)?;
    let mut new_index = vec![0; steps.len()];
    for (index, old) in order.iter().enumerate() {
        new_index[*old] = index;
    }
    let mut old: Vec<_> = std::mem::take(steps).into_iter().map(Some).collect();
    for index in order {
        let Some(mut operation) = old[index].take() else {
            return Err(FsFailure::new(
                FsFailureKind::Protocol,
                "duplicate dependency order entry",
            ));
        };
        operation.dependencies = edges[index]
            .iter()
            .map(|dependency| new_index[*dependency])
            .collect();
        steps.push(operation);
    }
    Ok(())
}

pub fn execute(
    kernel: &dyn StepKernel,
    plan: &PreparedBatch,
    contents: &std::collections::HashMap<usize, ropey::Rope>,
    token: &CancelToken,
) -> Vec<StepReceipt> {
    let mut receipts: Vec<StepReceipt> = Vec::with_capacity(plan.steps.len());
    for (step, operation) in plan.steps.iter().enumerate() {
        let outcome = if token.is_cancelled() {
            StepOutcome::Cancelled {
                detail: "cancelled before this step started".into(),
            }
        } else if operation.dependencies.iter().any(|dependency| {
            receipts
                .get(*dependency)
                .is_none_or(|receipt| !receipt.outcome.is_committed())
        }) {
            StepOutcome::Refused(conflict("a required earlier step did not commit"))
        } else {
            match operation.intent.location() {
                Some(location) if location.filesystem == kernel.namespace() => {
                    kernel.execute_one(operation, contents.get(&step), &receipts, token)
                }
                _ => StepOutcome::Refused(FsFailure::new(
                    FsFailureKind::Unsupported,
                    "step's namespace is not this kernel's admitted namespace",
                )),
            }
        };
        let uncertain = outcome.is_unconfirmed();
        receipts.push(StepReceipt {
            step,
            operation: operation.clone(),
            outcome,
        });
        if uncertain {
            receipts.extend(plan.steps.iter().enumerate().skip(step + 1).map(
                |(step, operation)| StepReceipt {
                    step,
                    operation: operation.clone(),
                    outcome: StepOutcome::Refused(conflict(
                        "an earlier outcome is unconfirmed; verify before further mutations",
                    )),
                },
            ));
            break;
        }
    }
    receipts
}

pub fn verify(
    kernel: &dyn StepKernel,
    receipt: &StepReceipt,
    token: &CancelToken,
) -> Result<VerifiedOutcome, FsFailure> {
    match receipt.operation.intent.location() {
        Some(location) if location.filesystem == kernel.namespace() => {
            kernel.verify_one(receipt, token)
        }
        _ => Err(FsFailure::new(
            FsFailureKind::Unsupported,
            "step's namespace is not this kernel's admitted namespace",
        )),
    }
}
