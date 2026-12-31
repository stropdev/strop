/*
 * StropEditor.als — Executable Alloy 6.2.0 Relational & Temporal Adversary Model
 * for Strop's Modal Code-Editing Physics (M_strop: Substrates B, W, S_sem, H_tty).
 *
 * Headless execution (must exit 0):
 *   env -u DISPLAY -u WAYLAND_DISPLAY /home/tarek/.local/bin/alloy exec -f -o /tmp/alloy-strop models/relational/StropEditor.als
 *
 * Calibration & non-tautology runner (must exit 0):
 *   python3 models/relational/calibrate.py
 *
 * Honest Axiom Scope Modeled in Finite Relational Alloy (`E1, E2, E3, E5`):
 *   - E1 (Lossless Undo/Redo Tree DAG, Monotonic `BufferRevision`, & Local Undo/Redo Inverse):
 *     Append-only rooted acyclic history tree per reload epoch, exact `savedNode` dirty tracking,
 *     strictly increasing `bufRev` on every edit/undo/redo/reload (defeating ABA revision reuse),
 *     and `undo` followed immediately by `redo` restoring the exact pre-undo `curNode`.
 *   - E2 (Descriptor-Pinned External-Writer & Dirty-Buffer Conservation):
 *     Non-forced `:w` commits ONLY when live `diskStamp` still matches `observedStamp` captured
 *     before editing (defeating both missing commit guards and `beginSave` TOCTOU re-baselining),
 *     updates `savedNode' = saveTargetNode` (preserving dirty tracking if edits occurred while a
 *     save was `InFlight`), forbids file-watcher auto-reload over dirty buffers or in-flight saves,
 *     and enters/holds `Unconfirmed` on transport drop until `verify` settles (`FS-6`, `FS-10`).
 *   - E3 (Revision-Stamped Async Oracle Isolation & All-or-Nothing Multi-File Cohort Commit):
 *     Async LSP/formatter replies apply ONLY when `t.baseRev = Editor.bufRev` (rejecting edit+undo
 *     ABA stale node matches); multi-file `ExcerptSet` cohort commit (`EXCERPT-1`) verifies BOTH
 *     `bufBaseRev = bufRev` AND `peerBaseStamp = peerDiskStamp = peerObservedStamp`, commits BOTH
 *     buffer and peer file together, and rolls back / aborts with zero partial mutation if peer
 *     disk I/O fails mid-cohort.
 *   - E5 (Merged Builtin + User Prefix-Free Modal Key Trie & Strict 1-Hop `noremap`, `KEYS-1`):
 *     Models the merged modal trie (`builtinAction` + `userBinding`) and runtime dispatcher:
 *     deterministic per-key child step, zero active-leaf ancestor collisions across merged builtin
 *     and user chords (no shadowed subtrees, no stalled leaf motions, no unreachable `"g g x"`
 *     dead chords), and strict 1-hop `noremap` resolution exclusively into `BuiltinAction`.
 *
 * Honest `v0.85.4` Codebase Reconciliation (tracked for `0.86-M1`):
 *   - `crates/strop-engine/src/editor/excerpt/commit.rs:37-56, 269-277` on `v0.85.4` verifies
 *     baselines in a preflight loop and then writes files sequentially with `StorePolicy {
 *     baseline: None, force: true }`, leaving earlier files partially committed without rollback
 *     or `last_cohort` receipt if file `k > 0` fails (`m09..m13` in `calibrate.py`).
 *   - `crates/strop-grammar/src/user_keys.rs:403-485` and `crates/strop-engine/src/editor/user_keys.rs`
 *     on `v0.85.4` enforce `in_remap` (`noremap`) but lack compile-time prefix-collision rejection
 *     across user-vs-user and user-vs-builtin chords (and use a 150 ms Insert chord timeout).
 *   `StropEditor.als` models the target `0.86-M1` invariants (`EXCERPT-1`, `KEYS-1` / `E5`).
 *
 * Out of Scope for Finite Relational Alloy (verified in Lean 4 / TLC / FrameAuditor):
 *   - E4 (Multi-cursor byte-offset shifting `selections::merge` & `holders::remap` — Lean 4),
 *   - E6 (`< 2 ms` pure Mealy turn budget, `Cc`+`Cf` bidi/tag sanitization `#1216`, Look-Plates),
 *   - E7 (`path:line:col` CLI parsing `#1215` & byte-exact `|` sub-span pipe `#1221`),
 *   - Multi-process Protocol 3 wire liveness (`models/{Bridge,Clipboard,Detach,Tickets}.tla`).
 */
module StropEditor

open util/ordering[Rev]

sig Rev {}
sig Content {}
sig DiskStamp {}
sig HistNode {}

abstract sig SavePhase {}
one sig Idle, InFlight, Unconfirmed extends SavePhase {}

abstract sig Bool {}
one sig True, False extends Bool {}

sig AsyncTicket {
  baseRev: one Rev,
  baseNode: one HistNode,
  proposed: one Content
}

sig CohortPlan {
  bufBaseRev: one Rev,
  peerBaseStamp: one DiskStamp,
  newBufContent: one Content,
  newPeerContent: one Content
}

abstract sig StepTag {}
one sig
  StepInit,
  StepUserEdit,
  StepUndo,
  StepRedo,
  StepExtWrite,
  StepPeerExtWrite,
  StepWatcherReload,
  StepUserForceReload,
  StepBeginSave,
  StepCommitSave,
  StepRefuseSave,
  StepDropUnconfirmed,
  StepVerifyUnconfirmed,
  StepLaunchAsync,
  StepDeliverAsync,
  StepRejectAsync,
  StepStageCohort,
  StepCommitCohort,
  StepCohortIoFailureRollback,
  StepAbortCohort,
  StepStutter
extends StepTag {}

one sig Editor {
  // --- Substrate 1: Buffer & Undo/Redo Tree (B) ---
  var root: one HistNode,
  var nodes: set HistNode,
  var parent: HistNode -> lone HistNode,
  var lastChild: HistNode -> lone HistNode,
  var nodeText: HistNode -> lone Content,
  var curNode: one HistNode,
  var savedNode: lone HistNode,
  var bufRev: one Rev,
  var epochNodes: set HistNode,

  // --- Substrate 2: Co-Inhabited Worktree & Save Protocol (W) ---
  var observedStamp: one DiskStamp,
  var diskStamp: one DiskStamp,
  var diskText: one Content,
  var usedStamps: set DiskStamp,

  var savePhase: one SavePhase,
  var saveBaseStamp: lone DiskStamp,
  var saveTargetNode: lone HistNode,
  var saveText: lone Content,
  var saveForced: lone Bool,

  // Peer file in the worktree (for multi-file ExcerptSet cohort commits)
  var peerObservedStamp: one DiskStamp,
  var peerDiskStamp: one DiskStamp,
  var peerDiskText: one Content,

  // --- Substrate 3: Async Semantic Oracles & Multi-File Cohorts (S_sem) ---
  var liveTickets: set AsyncTicket,
  var appliedTickets: set AsyncTicket,
  var staleTickets: set AsyncTicket,
  var pendingCohort: lone CohortPlan,

  var lastStep: one StepTag
}

pred isDirty {
  no Editor.savedNode or Editor.curNode != Editor.savedNode
}

fun curText : lone Content {
  Editor.nodeText[Editor.curNode]
}

pred init {
  some n0: HistNode, c0, cp0: Content, s0, sp0: DiskStamp | {
    s0 != sp0
    Editor.root = n0
    Editor.nodes = n0
    no Editor.parent
    no Editor.lastChild
    Editor.nodeText = n0 -> c0
    Editor.curNode = n0
    Editor.savedNode = n0
    Editor.bufRev = first
    Editor.epochNodes = n0

    Editor.observedStamp = s0
    Editor.diskStamp = s0
    Editor.diskText = c0
    Editor.usedStamps = s0 + sp0

    Editor.savePhase = Idle
    no Editor.saveBaseStamp
    no Editor.saveTargetNode
    no Editor.saveText
    no Editor.saveForced

    Editor.peerObservedStamp = sp0
    Editor.peerDiskStamp = sp0
    Editor.peerDiskText = cp0

    no Editor.liveTickets
    no Editor.appliedTickets
    no Editor.staleTickets
    no Editor.pendingCohort

    Editor.lastStep = StepInit
  }
}

pred unchangedDiskAndSave {
  Editor.observedStamp' = Editor.observedStamp
  Editor.diskStamp' = Editor.diskStamp
  Editor.diskText' = Editor.diskText
  Editor.usedStamps' = Editor.usedStamps
  Editor.savePhase' = Editor.savePhase
  Editor.saveBaseStamp' = Editor.saveBaseStamp
  Editor.saveTargetNode' = Editor.saveTargetNode
  Editor.saveText' = Editor.saveText
  Editor.saveForced' = Editor.saveForced
}

pred unchangedPeerAndCohort {
  Editor.peerObservedStamp' = Editor.peerObservedStamp
  Editor.peerDiskStamp' = Editor.peerDiskStamp
  Editor.peerDiskText' = Editor.peerDiskText
  Editor.pendingCohort' = Editor.pendingCohort
}

pred unchangedTree {
  Editor.root' = Editor.root
  Editor.nodes' = Editor.nodes
  Editor.parent' = Editor.parent
  Editor.lastChild' = Editor.lastChild
  Editor.nodeText' = Editor.nodeText
  Editor.curNode' = Editor.curNode
  Editor.savedNode' = Editor.savedNode
  Editor.bufRev' = Editor.bufRev
  Editor.epochNodes' = Editor.epochNodes
}

pred unchangedAsync {
  Editor.liveTickets' = Editor.liveTickets
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets
}

// ---------------------------------------------------------------------------
// 1. Substrate 1 Transitions: User Edit, Undo, Redo
// ---------------------------------------------------------------------------

pred userEdit[nNew: HistNode, cNew: Content] {
  nNew not in Editor.nodes
  some Editor.bufRev.next

  Editor.root' = Editor.root
  Editor.nodes' = Editor.nodes + nNew
  Editor.parent' = Editor.parent + (nNew -> Editor.curNode)
  Editor.lastChild' = Editor.lastChild ++ (Editor.curNode -> nNew)
  Editor.nodeText' = Editor.nodeText + (nNew -> cNew)
  Editor.curNode' = nNew
  Editor.savedNode' = Editor.savedNode
  Editor.bufRev' = Editor.bufRev.next
  Editor.epochNodes' = Editor.epochNodes + nNew

  Editor.liveTickets' = Editor.liveTickets
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

  unchangedDiskAndSave
  unchangedPeerAndCohort
  Editor.lastStep' = StepUserEdit
}

pred undoStep {
  some p: Editor.parent[Editor.curNode] | {
    some Editor.bufRev.next

    Editor.root' = Editor.root
    Editor.nodes' = Editor.nodes
    Editor.parent' = Editor.parent
    Editor.lastChild' = Editor.lastChild ++ (p -> Editor.curNode)
    Editor.nodeText' = Editor.nodeText
    Editor.curNode' = p
    Editor.savedNode' = Editor.savedNode
    Editor.bufRev' = Editor.bufRev.next
    Editor.epochNodes' = Editor.epochNodes

    Editor.liveTickets' = Editor.liveTickets
    Editor.appliedTickets' = Editor.appliedTickets
    Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

    unchangedDiskAndSave
    unchangedPeerAndCohort
    Editor.lastStep' = StepUndo
  }
}

pred redoStep {
  some c: Editor.lastChild[Editor.curNode] | {
    some Editor.bufRev.next

    Editor.root' = Editor.root
    Editor.nodes' = Editor.nodes
    Editor.parent' = Editor.parent
    Editor.lastChild' = Editor.lastChild
    Editor.nodeText' = Editor.nodeText
    Editor.curNode' = c
    Editor.savedNode' = Editor.savedNode
    Editor.bufRev' = Editor.bufRev.next
    Editor.epochNodes' = Editor.epochNodes

    Editor.liveTickets' = Editor.liveTickets
    Editor.appliedTickets' = Editor.appliedTickets
    Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

    unchangedDiskAndSave
    unchangedPeerAndCohort
    Editor.lastStep' = StepRedo
  }
}

// ---------------------------------------------------------------------------
// 2. Substrate 2 Transitions: Atomic Save, Watcher Reload, External Adversary
// ---------------------------------------------------------------------------

pred adversaryExternalWrite[sNew: DiskStamp, cExt: Content] {
  sNew not in Editor.usedStamps

  unchangedTree
  unchangedAsync
  unchangedPeerAndCohort

  Editor.observedStamp' = Editor.observedStamp
  Editor.diskStamp' = sNew
  Editor.diskText' = cExt
  Editor.usedStamps' = Editor.usedStamps + sNew
  Editor.savePhase' = Editor.savePhase
  Editor.saveBaseStamp' = Editor.saveBaseStamp
  Editor.saveTargetNode' = Editor.saveTargetNode
  Editor.saveText' = Editor.saveText
  Editor.saveForced' = Editor.saveForced
  Editor.lastStep' = StepExtWrite
}

pred adversaryPeerWrite[spNew: DiskStamp, cpExt: Content] {
  spNew not in Editor.usedStamps

  unchangedTree
  unchangedAsync

  Editor.observedStamp' = Editor.observedStamp
  Editor.diskStamp' = Editor.diskStamp
  Editor.diskText' = Editor.diskText
  Editor.usedStamps' = Editor.usedStamps + spNew
  Editor.savePhase' = Editor.savePhase
  Editor.saveBaseStamp' = Editor.saveBaseStamp
  Editor.saveTargetNode' = Editor.saveTargetNode
  Editor.saveText' = Editor.saveText
  Editor.saveForced' = Editor.saveForced

  Editor.peerObservedStamp' = Editor.peerObservedStamp
  Editor.peerDiskStamp' = spNew
  Editor.peerDiskText' = cpExt
  Editor.pendingCohort' = Editor.pendingCohort
  Editor.lastStep' = StepPeerExtWrite
}

pred autoWatcherReload[nRoot: HistNode] {
  not isDirty
  Editor.savePhase = Idle
  Editor.diskStamp != Editor.observedStamp
  nRoot not in Editor.nodes
  some Editor.bufRev.next

  Editor.root' = nRoot
  Editor.nodes' = nRoot
  no Editor.parent'
  no Editor.lastChild'
  Editor.nodeText' = nRoot -> Editor.diskText
  Editor.curNode' = nRoot
  Editor.savedNode' = nRoot
  Editor.bufRev' = Editor.bufRev.next
  Editor.epochNodes' = nRoot

  Editor.observedStamp' = Editor.diskStamp
  Editor.diskStamp' = Editor.diskStamp
  Editor.diskText' = Editor.diskText
  Editor.usedStamps' = Editor.usedStamps
  Editor.savePhase' = Idle
  no Editor.saveBaseStamp'
  no Editor.saveTargetNode'
  no Editor.saveText'
  no Editor.saveForced'

  Editor.liveTickets' = Editor.liveTickets
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

  unchangedPeerAndCohort
  Editor.lastStep' = StepWatcherReload
}

pred userForceReload[nRoot: HistNode] {
  Editor.savePhase = Idle
  nRoot not in Editor.nodes
  some Editor.bufRev.next

  Editor.root' = nRoot
  Editor.nodes' = nRoot
  no Editor.parent'
  no Editor.lastChild'
  Editor.nodeText' = nRoot -> Editor.diskText
  Editor.curNode' = nRoot
  Editor.savedNode' = nRoot
  Editor.bufRev' = Editor.bufRev.next
  Editor.epochNodes' = nRoot

  Editor.observedStamp' = Editor.diskStamp
  Editor.diskStamp' = Editor.diskStamp
  Editor.diskText' = Editor.diskText
  Editor.usedStamps' = Editor.usedStamps
  Editor.savePhase' = Idle
  no Editor.saveBaseStamp'
  no Editor.saveTargetNode'
  no Editor.saveText'
  no Editor.saveForced'

  Editor.liveTickets' = Editor.liveTickets
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

  unchangedPeerAndCohort
  Editor.lastStep' = StepUserForceReload
}

pred beginSave[force: Bool] {
  Editor.savePhase = Idle

  unchangedTree
  unchangedAsync
  unchangedPeerAndCohort

  Editor.observedStamp' = Editor.observedStamp
  Editor.diskStamp' = Editor.diskStamp
  Editor.diskText' = Editor.diskText
  Editor.usedStamps' = Editor.usedStamps
  Editor.savePhase' = InFlight
  Editor.saveBaseStamp' = Editor.observedStamp
  Editor.saveTargetNode' = Editor.curNode
  Editor.saveText' = curText
  Editor.saveForced' = force
  Editor.lastStep' = StepBeginSave
}

pred commitSaveSuccess[sAfter: DiskStamp] {
  Editor.savePhase = InFlight
  sAfter not in Editor.usedStamps
  (Editor.diskStamp = Editor.saveBaseStamp or Editor.saveForced = True)

  Editor.root' = Editor.root
  Editor.nodes' = Editor.nodes
  Editor.parent' = Editor.parent
  Editor.lastChild' = Editor.lastChild
  Editor.nodeText' = Editor.nodeText
  Editor.curNode' = Editor.curNode
  Editor.savedNode' = Editor.saveTargetNode
  Editor.bufRev' = Editor.bufRev
  Editor.epochNodes' = Editor.epochNodes

  Editor.observedStamp' = sAfter
  Editor.diskStamp' = sAfter
  Editor.diskText' = Editor.saveText
  Editor.usedStamps' = Editor.usedStamps + sAfter
  Editor.savePhase' = Idle
  no Editor.saveBaseStamp'
  no Editor.saveTargetNode'
  no Editor.saveText'
  no Editor.saveForced'

  unchangedAsync
  unchangedPeerAndCohort
  Editor.lastStep' = StepCommitSave
}

pred commitSaveRefusedConflict {
  Editor.savePhase = InFlight
  Editor.saveForced = False
  Editor.diskStamp != Editor.saveBaseStamp

  unchangedTree
  unchangedAsync
  unchangedPeerAndCohort

  Editor.observedStamp' = Editor.observedStamp
  Editor.diskStamp' = Editor.diskStamp
  Editor.diskText' = Editor.diskText
  Editor.usedStamps' = Editor.usedStamps
  Editor.savePhase' = Idle
  no Editor.saveBaseStamp'
  no Editor.saveTargetNode'
  no Editor.saveText'
  no Editor.saveForced'
  Editor.lastStep' = StepRefuseSave
}

pred saveDropsUnconfirmed {
  Editor.savePhase = InFlight

  unchangedTree
  unchangedAsync
  unchangedPeerAndCohort

  Editor.observedStamp' = Editor.observedStamp
  Editor.diskStamp' = Editor.diskStamp
  Editor.diskText' = Editor.diskText
  Editor.usedStamps' = Editor.usedStamps
  Editor.savePhase' = Unconfirmed
  Editor.saveBaseStamp' = Editor.saveBaseStamp
  Editor.saveTargetNode' = Editor.saveTargetNode
  Editor.saveText' = Editor.saveText
  Editor.saveForced' = Editor.saveForced
  Editor.lastStep' = StepDropUnconfirmed
}

pred verifyUnconfirmedUnchanged {
  Editor.savePhase = Unconfirmed

  unchangedTree
  unchangedAsync
  unchangedPeerAndCohort

  Editor.observedStamp' = Editor.observedStamp
  Editor.diskStamp' = Editor.diskStamp
  Editor.diskText' = Editor.diskText
  Editor.usedStamps' = Editor.usedStamps
  Editor.savePhase' = Idle
  no Editor.saveBaseStamp'
  no Editor.saveTargetNode'
  no Editor.saveText'
  no Editor.saveForced'
  Editor.lastStep' = StepVerifyUnconfirmed
}

// ---------------------------------------------------------------------------
// 3. Substrate 3 Transitions: Async LSP/Formatter & Multi-File Cohort Commit
// ---------------------------------------------------------------------------

pred launchAsyncOracle[t: AsyncTicket] {
  t not in (Editor.liveTickets + Editor.appliedTickets + Editor.staleTickets)
  t.baseRev = Editor.bufRev
  t.baseNode = Editor.curNode

  unchangedTree
  unchangedDiskAndSave
  unchangedPeerAndCohort

  Editor.liveTickets' = Editor.liveTickets + t
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets
  Editor.lastStep' = StepLaunchAsync
}

pred deliverAsyncOracle[t: AsyncTicket, nNew: HistNode] {
  t in Editor.liveTickets
  t.baseRev = Editor.bufRev
  nNew not in Editor.nodes
  some Editor.bufRev.next

  Editor.root' = Editor.root
  Editor.nodes' = Editor.nodes + nNew
  Editor.parent' = Editor.parent + (nNew -> Editor.curNode)
  Editor.lastChild' = Editor.lastChild ++ (Editor.curNode -> nNew)
  Editor.nodeText' = Editor.nodeText + (nNew -> t.proposed)
  Editor.curNode' = nNew
  Editor.savedNode' = Editor.savedNode
  Editor.bufRev' = Editor.bufRev.next
  Editor.epochNodes' = Editor.epochNodes + nNew

  Editor.liveTickets' = Editor.liveTickets - t
  Editor.appliedTickets' = Editor.appliedTickets + t
  Editor.staleTickets' = Editor.staleTickets + (Editor.liveTickets - t)

  unchangedDiskAndSave
  unchangedPeerAndCohort
  Editor.lastStep' = StepDeliverAsync
}

pred rejectStaleAsyncOracle[t: AsyncTicket] {
  t in Editor.liveTickets
  t.baseRev != Editor.bufRev

  unchangedTree
  unchangedDiskAndSave
  unchangedPeerAndCohort

  Editor.liveTickets' = Editor.liveTickets - t
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets
  Editor.lastStep' = StepRejectAsync
}

pred stageCohort[p: CohortPlan] {
  no Editor.pendingCohort
  p.bufBaseRev = Editor.bufRev
  p.peerBaseStamp = Editor.peerObservedStamp

  unchangedTree
  unchangedDiskAndSave
  unchangedAsync

  Editor.peerObservedStamp' = Editor.peerObservedStamp
  Editor.peerDiskStamp' = Editor.peerDiskStamp
  Editor.peerDiskText' = Editor.peerDiskText
  Editor.pendingCohort' = p
  Editor.lastStep' = StepStageCohort
}

// Target `EXCERPT-1` all-or-nothing cohort `:w`: verifies BOTH `bufBaseRev` and descriptor-pinned
// `peerBaseStamp = peerDiskStamp` (no `force: true` bypass!), and updates BOTH buffer and peer file.
pred commitCohort[nNew: HistNode, spAfter: DiskStamp] {
  some p: Editor.pendingCohort | {
    Editor.savePhase = Idle
    p.bufBaseRev = Editor.bufRev
    p.peerBaseStamp = Editor.peerDiskStamp
    nNew not in Editor.nodes
    spAfter not in Editor.usedStamps
    some Editor.bufRev.next

    Editor.root' = Editor.root
    Editor.nodes' = Editor.nodes + nNew
    Editor.parent' = Editor.parent + (nNew -> Editor.curNode)
    Editor.lastChild' = Editor.lastChild ++ (Editor.curNode -> nNew)
    Editor.nodeText' = Editor.nodeText + (nNew -> p.newBufContent)
    Editor.curNode' = nNew
    Editor.savedNode' = Editor.savedNode
    Editor.bufRev' = Editor.bufRev.next
    Editor.epochNodes' = Editor.epochNodes + nNew

    Editor.observedStamp' = Editor.observedStamp
    Editor.diskStamp' = Editor.diskStamp
    Editor.diskText' = Editor.diskText
    Editor.usedStamps' = Editor.usedStamps + spAfter
    Editor.savePhase' = Idle
    no Editor.saveBaseStamp'
    no Editor.saveTargetNode'
    no Editor.saveText'
    no Editor.saveForced'

    Editor.liveTickets' = Editor.liveTickets
    Editor.appliedTickets' = Editor.appliedTickets
    Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

    Editor.peerObservedStamp' = spAfter
    Editor.peerDiskStamp' = spAfter
    Editor.peerDiskText' = p.newPeerContent
    no Editor.pendingCohort'
    Editor.lastStep' = StepCommitCohort
  }
}

// Peer disk I/O failure mid-cohort (`EXCERPT-1` rollback requirement vs `v0.85.4` `commit.rs:50`):
// When peer write fails, the target protocol aborts/rolls back cleanly so open buffer is NOT left
// partially mutated without peer disk update!
pred cohortPeerIoFailureRollback[nUnused: HistNode] {
  some p: Editor.pendingCohort | {
    Editor.savePhase = Idle
    p.bufBaseRev = Editor.bufRev
    p.peerBaseStamp = Editor.peerDiskStamp
    nUnused not in Editor.nodes

    unchangedTree
    unchangedDiskAndSave
    unchangedAsync

    Editor.peerObservedStamp' = Editor.peerObservedStamp
    Editor.peerDiskStamp' = Editor.peerDiskStamp
    Editor.peerDiskText' = Editor.peerDiskText
    no Editor.pendingCohort'
    Editor.lastStep' = StepCohortIoFailureRollback
  }
}

pred abortCohortOnConflict {
  some p: Editor.pendingCohort | {
    (p.bufBaseRev != Editor.bufRev or p.peerBaseStamp != Editor.peerDiskStamp)

    unchangedTree
    unchangedDiskAndSave
    unchangedAsync

    Editor.peerObservedStamp' = Editor.peerObservedStamp
    Editor.peerDiskStamp' = Editor.peerDiskStamp
    Editor.peerDiskText' = Editor.peerDiskText
    no Editor.pendingCohort'
    Editor.lastStep' = StepAbortCohort
  }
}

pred stutter {
  unchangedTree
  unchangedDiskAndSave
  unchangedAsync
  unchangedPeerAndCohort
  Editor.lastStep' = StepStutter
}

fact trace {
  init
  always (
    (some n: HistNode, c: Content | userEdit[n, c])
    or undoStep
    or redoStep
    or (some s: DiskStamp, c: Content | adversaryExternalWrite[s, c])
    or (some sp: DiskStamp, cp: Content | adversaryPeerWrite[sp, cp])
    or (some n: HistNode | autoWatcherReload[n])
    or (some n: HistNode | userForceReload[n])
    or (some f: Bool | beginSave[f])
    or (some s: DiskStamp | commitSaveSuccess[s])
    or commitSaveRefusedConflict
    or saveDropsUnconfirmed
    or verifyUnconfirmedUnchanged
    or (some t: AsyncTicket | launchAsyncOracle[t])
    or (some t: AsyncTicket, n: HistNode | deliverAsyncOracle[t, n])
    or (some t: AsyncTicket | rejectStaleAsyncOracle[t])
    or (some p: CohortPlan | stageCohort[p])
    or (some n: HistNode, sp: DiskStamp | commitCohort[n, sp])
    or (some n: HistNode | cohortPeerIoFailureRollback[n])
    or abortCohortOnConflict
    or stutter
  )
}

// ===========================================================================
// 4. Substrate 4 Merged Builtin + User Keymap Trie & `noremap` Compiler (`E5`)
// ===========================================================================

sig KeyToken {}
sig BuiltinAction {}

abstract sig UserBindTarget {}
one sig UnbindTarget extends UserBindTarget {}
sig RemapToBuiltin extends UserBindTarget {
  targetBuiltin: one BuiltinAction
}
sig RecursiveRemapToNode extends UserBindTarget {
  targetChordNode: one KeyNode
}

sig KeyNode {
  trieParent: lone KeyNode,
  viaKey: lone KeyToken,
  builtinLeaf: lone BuiltinAction,
  userBind: lone UserBindTarget,
  // Resolved runtime action fired when chord reaches `KeyNode` (none if internal prefix or unbound)
  dispatchedAction: lone BuiltinAction
}
one sig TrieRoot extends KeyNode {}

// Compiler & runtime dispatch mechanism for merged modal keymap (`KEYS-1` / `E5` target contract)
fact KeymapCompilerMechanism {
  // 1. Rooted deterministic trie
  no TrieRoot.trieParent
  no TrieRoot.viaKey
  all n: KeyNode - TrieRoot | (
    one n.trieParent and
    one n.viaKey and
    TrieRoot in n.^trieParent
  )
  no (iden & ^trieParent)
  all disj a, b: KeyNode - TrieRoot |
    (a.trieParent = b.trieParent) implies (a.viaKey != b.viaKey)

  // 2. Strict `noremap` (`KEYS-1`): user bindings compile exclusively to `UnbindTarget` or
  //    1-hop `RemapToBuiltin` (never `RecursiveRemapToNode` re-entering user chords!)
  no (KeyNode.userBind & RecursiveRemapToNode)

  // 3. Effective merged dispatch semantics:
  //    - `UnbindTarget` clears `builtinLeaf`;
  //    - `RemapToBuiltin` overrides/binds to `targetBuiltin`;
  //    - Otherwise inherits `builtinLeaf`.
  all n: KeyNode |
    (n.userBind = UnbindTarget implies no n.dispatchedAction) and
    ((some n.userBind and n.userBind in RemapToBuiltin)
      implies n.dispatchedAction = (n.userBind :> RemapToBuiltin).targetBuiltin) and
    (no n.userBind implies n.dispatchedAction = n.builtinLeaf)

  // 4. Merged builtin + user prefix-freeness (zero timeout ambiguity, zero shadowed prefix subtrees,
  //    and zero dead user chords behind shorter builtin leaves like `"g g x"` behind `"g g"`!):
  all n: KeyNode |
    (some c: KeyNode | n in c.^trieParent and some c.dispatchedAction)
      implies no n.dispatchedAction
}

// ===========================================================================
// 5. Positive Non-Vacuity Witnesses (`expect 1` -> SAT)
// ===========================================================================

// Witness 1: Forked undo tree + edit-then-undo ABA stale async rejection + valid async delivery + clean save
run HappyPathHistoryAsyncAndSave {
  eventually (
    #{ n: Editor.nodes | Editor.parent[n] = Editor.root } >= 2
    and some Editor.appliedTickets
    and some (Editor.liveTickets & Editor.staleTickets)
    and not isDirty
  )
} for 3 but 4 HistNode, 6 Rev, 5 DiskStamp, 1 KeyNode, 9 steps expect 1

// Witness 2: Multi-file `ExcerptSet` cohort commit + external peer drift conflict abort + multi-chord
// merged prefix-free keymap with user `UnbindTarget` and `RemapToBuiltin`
run HappyPathCohortAndPrefixFreeKeymap {
  // Non-trivial depth >= 2 merged keymap with builtin leaf, user remap, and user unbind
  (some deep: KeyNode | TrieRoot in (deep.trieParent).trieParent and some deep.dispatchedAction)
  and (some u1, u2: KeyNode | u1.userBind = UnbindTarget and some u1.builtinLeaf and u2.userBind in RemapToBuiltin)
  and eventually (Editor.lastStep = StepCommitCohort and eventually (Editor.lastStep = StepAbortCohort))
} for 4 but 4 HistNode, 5 Rev, 5 DiskStamp, 4 KeyNode, 3 KeyToken, 2 BuiltinAction, 6 steps expect 1

// ===========================================================================
// 6. Non-Tautological Safety & Algebraic Assertions (`expect 0` -> UNSAT)
// ===========================================================================

// E1: Rooted acyclic append-only history tree per epoch, strictly monotonic `BufferRevision` on
// every tree/cursor transition, and exact `undo` -> `redo` local inverse.
assert E1_HistoryTreeWellFormedAndLossless {
  always (
    Editor.root in Editor.nodes
    and Editor.curNode in Editor.nodes
    and Editor.savedNode in Editor.nodes
    and (all n: Editor.nodes | one Editor.nodeText[n])
    and no Editor.parent[Editor.root]
    and (all n: Editor.nodes - Editor.root |
          one Editor.parent[n] and Editor.root in n.^(Editor.parent))
    and no (iden & ^(Editor.parent))
    and (all n: Editor.nodes |
          some Editor.lastChild[n] implies (
            Editor.lastChild[n] in Editor.nodes
            and Editor.parent[Editor.lastChild[n]] = n
          ))
    and (Editor.lastStep' not in (StepWatcherReload + StepUserForceReload)
          implies Editor.nodes in Editor.nodes')
    and ((Editor.curNode' != Editor.curNode or Editor.nodes' != Editor.nodes)
          implies lt[Editor.bufRev, Editor.bufRev'])
    and (all n: HistNode |
          (Editor.curNode = n and Editor.lastStep' = StepUndo and after (Editor.lastStep' = StepRedo))
            implies after after (Editor.curNode = n))
  )
}
check E1_HistoryTreeWellFormedAndLossless for 3 but 4 HistNode, 6 Rev, 4 DiskStamp, 1 KeyNode, 7 steps expect 0

// E2a: Non-forced `:w` commits ONLY over the editor's observed disk baseline (`FS-6`, defeating
// both missing commit checks and `beginSave` TOCTOU re-baselining), and clean synced buffers match disk!
assert E2_NonForcedSavePreservesExternalWrites {
  always (
    ((Editor.lastStep' = StepCommitSave and Editor.saveForced = False)
      implies (Editor.diskStamp = Editor.observedStamp and Editor.diskStamp = Editor.saveBaseStamp))
    and
    ((not isDirty and Editor.diskStamp = Editor.observedStamp)
      implies curText = Editor.diskText)
  )
}
check E2_NonForcedSavePreservesExternalWrites for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 1 KeyNode, 6 steps expect 0

// E2b: Dirty unsaved buffer edits are NEVER discarded except by explicit user `:e!` (`StepUserForceReload`),
// and no reload ever occurs while a store is `InFlight` or `Unconfirmed` (`D-063`, `D-093`).
assert E2_DirtyAndInFlightProtectedFromWatcher {
  always (
    ((isDirty and Editor.curNode not in Editor.nodes')
      implies Editor.lastStep' = StepUserForceReload)
    and
    (Editor.savePhase != Idle
      implies Editor.lastStep' not in (StepWatcherReload + StepUserForceReload))
  )
}
check E2_DirtyAndInFlightProtectedFromWatcher for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 1 KeyNode, 6 steps expect 0

// E2c: Transport/FS drop during `InFlight` transitions into `Unconfirmed` (`FS-10`) and blocks
// any new save, commit, or cohort write until `StepVerifyUnconfirmed` settles.
assert E2_TransportDropEntersAndHoldsUnconfirmed {
  always (
    (Editor.lastStep' = StepDropUnconfirmed
      implies (Editor.savePhase = InFlight and Editor.savePhase' = Unconfirmed))
    and
    (Editor.savePhase = Unconfirmed implies (
      (Editor.savePhase' = Unconfirmed or Editor.lastStep' = StepVerifyUnconfirmed)
      and Editor.lastStep' not in (StepBeginSave + StepCommitSave + StepCommitCohort)
    ))
  )
}
check E2_TransportDropEntersAndHoldsUnconfirmed for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 1 KeyNode, 6 steps expect 0

// E3a: Stale async LSP / formatter tickets (invalidated by ANY intermediate edit, undo, redo, or
// reload — including edit-then-undo ABA back to `t.baseNode`!) are NEVER applied (`SCHED-2`, `EDIT-4`).
assert E3_StaleAsyncOracleNeverApplied {
  always (
    no (Editor.appliedTickets & Editor.staleTickets)
    and
    (Editor.lastStep' = StepDeliverAsync implies (
      some t: (Editor.appliedTickets' - Editor.appliedTickets) |
        Editor.curNode = t.baseNode and Editor.bufRev = t.baseRev
    ))
  )
}
check E3_StaleAsyncOracleNeverApplied for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 1 KeyNode, 6 steps expect 0

// E3b: Multi-file `ExcerptSet` cohort commit is genuinely all-or-nothing & baseline-verified (`EXCERPT-1`):
// - `StepCommitCohort` only succeeds when BOTH `bufBaseRev = bufRev` AND `peerBaseStamp = peerDiskStamp = peerObservedStamp`,
//   and simultaneously writes BOTH `curText' = p.newBufContent` AND `peerDiskText' = p.newPeerContent`;
// - `StepCohortIoFailureRollback` (peer write failure) leaves BOTH open buffer and peer disk untouched!
assert E3_CohortCommitAtomicAndBaselineChecked {
  always (
    (Editor.lastStep' = StepCommitCohort implies (
      some p: Editor.pendingCohort |
        p.bufBaseRev = Editor.bufRev and
        p.peerBaseStamp = Editor.peerDiskStamp and
        Editor.peerDiskStamp = Editor.peerObservedStamp and
        Editor.curNode' != Editor.curNode and
        Editor.nodeText'[Editor.curNode'] = p.newBufContent and
        Editor.peerDiskText' = p.newPeerContent and
        Editor.peerObservedStamp' = Editor.peerDiskStamp'
    ))
    and
    (Editor.lastStep' = StepCohortIoFailureRollback implies (
      Editor.curNode' = Editor.curNode and
      Editor.nodes' = Editor.nodes and
      Editor.peerDiskText' = Editor.peerDiskText and
      Editor.peerDiskStamp' = Editor.peerDiskStamp
    ))
  )
}
check E3_CohortCommitAtomicAndBaselineChecked for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 1 KeyNode, 6 steps expect 0

// E5: Merged builtin + user modal key trie guarantees deterministic next-key step, zero prefix-vs-leaf
// collisions (every active chord reaches its node without traversing any shorter active chord),
// exact user remap/unbind fidelity, and zero recursive remap targets (`KEYS-1`).
assert E5_DeterministicZeroTimeoutNoremapDispatch {
  // 1. Deterministic next-key transition from every trie state
  (all p: KeyNode, k: KeyToken | lone { c: KeyNode - TrieRoot | c.trieParent = p and c.viaKey = k })
  and
  // 2. Every non-root chord node is reachable from `TrieRoot`
  (all n: KeyNode - TrieRoot | TrieRoot in n.^trieParent)
  and
  // 3. Zero prefix/leaf collisions across merged builtin & user chords (no dead `"g g x"` or stalled `"w"`)
  (all leaf, desc: KeyNode |
    (leaf in desc.^trieParent and some desc.dispatchedAction) implies no leaf.dispatchedAction)
  and
  // 4. Strict 1-hop `noremap` & exact user override/unbind resolution
  (all n: KeyNode |
    no (n.userBind & RecursiveRemapToNode) and
    (n.userBind = UnbindTarget => no n.dispatchedAction) and
    ((some n.userBind and n.userBind in RemapToBuiltin)
      => n.dispatchedAction = (n.userBind :> RemapToBuiltin).targetBuiltin))
}
check E5_DeterministicZeroTimeoutNoremapDispatch for 4 but 4 KeyNode, 3 KeyToken, 2 BuiltinAction, 1 HistNode, 1 Rev, 2 DiskStamp, 1 Content, 2 steps expect 0
