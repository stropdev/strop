// StropEditor.als — Executable Alloy 6.2.0 Relational & Temporal Adversary Model
// for Strop's Modal Code-Editing Physics (M_strop: Substrates B, W, S_sem, H_tty).
//
// Models simultaneously:
//   1. E1 — Immutable Undo/Redo History Tree DAG, branch conservation across undo+edit,
//           exact save-point dirty tracking, and strictly monotonic BufferRevision
//           (even across Undo/Redo/Jump, defeating ABA revision reuse).
//   2. E2 — Co-Inhabited Worktree & External-Writer Conflict Conservation:
//           concurrent external mutations (git checkout, formatters, coding agents
//           haft / claude / tally box, kerf splice) racing against dirty buffers,
//           file-watcher auto-reloads, in-flight atomic saves, and unconfirmed SSH/FS
//           outcomes (FS-6, FS-9, FS-10, D-063).
//   3. E3 — Asynchronous Semantic Oracles (LSP / external formatter tickets) and
//           Multi-File ExcerptSet Cohort Atomicity (EXCERPT-1): version-stamped
//           stale-reply rejection and all-or-nothing cross-file cohort commit.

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

  // Track which HistNodes existed at any point in the current tree epoch
  // (reset only on explicit reload).
  var epochNodes: set HistNode,
  var explicitReloaded: lone Bool,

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
  // Tracks whether an external writer mutated disk since the editor's observedStamp
  var externalDrifted: one Bool,

  // Peer file in the worktree (for multi-file ExcerptSet cohort commits)
  var peerObservedStamp: one DiskStamp,
  var peerDiskStamp: one DiskStamp,
  var peerDiskText: one Content,

  // --- Substrate 3: Async Semantic Oracles & Multi-File Cohorts (S_sem) ---
  var liveTickets: set AsyncTicket,
  var appliedTickets: set AsyncTicket,
  // Set of tickets invalidated by any subsequent buffer transition
  var staleTickets: set AsyncTicket,

  var pendingCohort: lone CohortPlan,
  var lastCohortBufCommitted: one Bool,
  var lastCohortPeerCommitted: one Bool
}

// Derived predicate: buffer has unsaved modifications relative to its saved history node
pred isDirty {
  no Editor.savedNode or Editor.curNode != Editor.savedNode
}

// Derived current buffer text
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
    Editor.explicitReloaded = False

    Editor.observedStamp = s0
    Editor.diskStamp = s0
    Editor.diskText = c0
    Editor.usedStamps = s0 + sp0

    Editor.savePhase = Idle
    no Editor.saveBaseStamp
    no Editor.saveTargetNode
    no Editor.saveText
    no Editor.saveForced
    Editor.externalDrifted = False

    Editor.peerObservedStamp = sp0
    Editor.peerDiskStamp = sp0
    Editor.peerDiskText = cp0

    no Editor.liveTickets
    no Editor.appliedTickets
    no Editor.staleTickets

    no Editor.pendingCohort
    Editor.lastCohortBufCommitted = False
    Editor.lastCohortPeerCommitted = False
  }
}

// Frame helpers to avoid missing-var bugs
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
  Editor.externalDrifted' = Editor.externalDrifted
}

pred unchangedPeerAndCohort {
  Editor.peerObservedStamp' = Editor.peerObservedStamp
  Editor.peerDiskStamp' = Editor.peerDiskStamp
  Editor.peerDiskText' = Editor.peerDiskText
  Editor.pendingCohort' = Editor.pendingCohort
  Editor.lastCohortBufCommitted' = False
  Editor.lastCohortPeerCommitted' = False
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
  Editor.explicitReloaded' = False
}

pred unchangedAsync {
  Editor.liveTickets' = Editor.liveTickets
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets
}

// ---------------------------------------------------------------------------
// 1. Substrate 1 Transitions: User Edit, Undo, Redo, Undo-Tree Jump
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
  Editor.explicitReloaded' = False

  // Every currently live ticket becomes stale because BufferRevision advanced!
  Editor.liveTickets' = Editor.liveTickets
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

  unchangedDiskAndSave
  unchangedPeerAndCohort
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
    // Crucial Strop law (edit.md): Undo moves text back AND BufferRevision forward!
    Editor.bufRev' = Editor.bufRev.next
    Editor.epochNodes' = Editor.epochNodes
    Editor.explicitReloaded' = False

    Editor.liveTickets' = Editor.liveTickets
    Editor.appliedTickets' = Editor.appliedTickets
    Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

    unchangedDiskAndSave
    unchangedPeerAndCohort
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
    Editor.explicitReloaded' = False

    Editor.liveTickets' = Editor.liveTickets
    Editor.appliedTickets' = Editor.appliedTickets
    Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

    unchangedDiskAndSave
    unchangedPeerAndCohort
  }
}

// ---------------------------------------------------------------------------
// 2. Substrate 2 Transitions: Atomic Save, Watcher Reload, External Adversary
// ---------------------------------------------------------------------------

// Adversary: concurrent external process (git checkout, haft/claude agent, cargo fmt)
// mutates the primary file on disk at ANY moment.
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
  Editor.externalDrifted' = True
}

// Adversary: concurrent external process mutates the peer file on disk.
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
  Editor.externalDrifted' = Editor.externalDrifted

  Editor.peerObservedStamp' = Editor.peerObservedStamp
  Editor.peerDiskStamp' = spNew
  Editor.peerDiskText' = cpExt
  Editor.pendingCohort' = Editor.pendingCohort
  Editor.lastCohortBufCommitted' = False
  Editor.lastCohortPeerCommitted' = False
}

// File-watcher auto-reload (D-063, D-093): permitted ONLY when buffer is clean
// (!isDirty) AND no store is in flight / unconfirmed.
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
  Editor.explicitReloaded' = True

  Editor.observedStamp' = Editor.diskStamp
  Editor.diskStamp' = Editor.diskStamp
  Editor.diskText' = Editor.diskText
  Editor.usedStamps' = Editor.usedStamps
  Editor.savePhase' = Idle
  no Editor.saveBaseStamp'
  no Editor.saveTargetNode'
  no Editor.saveText'
  no Editor.saveForced'
  Editor.externalDrifted' = False

  Editor.liveTickets' = Editor.liveTickets
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

  unchangedPeerAndCohort
}

// Explicit user `:e!` discarding dirty edits and reloading disk.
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
  Editor.explicitReloaded' = True

  Editor.observedStamp' = Editor.diskStamp
  Editor.diskStamp' = Editor.diskStamp
  Editor.diskText' = Editor.diskText
  Editor.usedStamps' = Editor.usedStamps
  Editor.savePhase' = Idle
  no Editor.saveBaseStamp'
  no Editor.saveTargetNode'
  no Editor.saveText'
  no Editor.saveForced'
  Editor.externalDrifted' = False

  Editor.liveTickets' = Editor.liveTickets
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

  unchangedPeerAndCohort
}

// Launch atomic save (`:w` -> force = False, `:w!` -> force = True).
// FS-10: forbidden while another save is InFlight or Unconfirmed!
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
  Editor.externalDrifted' = Editor.externalDrifted
}

// Atomic temp + fsync + rename commit: checks descriptor baseline right before publish (FS-6).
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
  Editor.explicitReloaded' = False

  Editor.observedStamp' = sAfter
  Editor.diskStamp' = sAfter
  Editor.diskText' = Editor.saveText
  Editor.usedStamps' = Editor.usedStamps + sAfter
  Editor.savePhase' = Idle
  no Editor.saveBaseStamp'
  no Editor.saveTargetNode'
  no Editor.saveText'
  no Editor.saveForced'
  Editor.externalDrifted' = False

  unchangedAsync
  unchangedPeerAndCohort
}

// Save refused due to external baseline conflict on non-forced `:w` (FS-6).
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
  Editor.externalDrifted' = Editor.externalDrifted
}

// Transport / SSH / FS drop leaving outcome Unconfirmed (FS-10):
// the rename either did not happen, or happened before drop.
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
  Editor.externalDrifted' = Editor.externalDrifted
}

// Re-verify an Unconfirmed save before permitting any further writes (FS-10).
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
  Editor.externalDrifted' = Editor.externalDrifted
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
}

// Apply async LSP edit / external formatter reply: MUST match monotonic bufRev (SCHED-2, EDIT-4)!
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
  Editor.explicitReloaded' = False

  Editor.liveTickets' = Editor.liveTickets - t
  Editor.appliedTickets' = Editor.appliedTickets + t
  Editor.staleTickets' = Editor.staleTickets + (Editor.liveTickets - t)

  unchangedDiskAndSave
  unchangedPeerAndCohort
}

// Drop stale async LSP / formatter reply cleanly when bufRev moved (SCHED-2, FMT-1).
pred rejectStaleAsyncOracle[t: AsyncTicket] {
  t in Editor.liveTickets
  t.baseRev != Editor.bufRev

  unchangedTree
  unchangedDiskAndSave
  unchangedPeerAndCohort

  Editor.liveTickets' = Editor.liveTickets - t
  Editor.appliedTickets' = Editor.appliedTickets
  Editor.staleTickets' = Editor.staleTickets
}

// Prepare a multi-file ExcerptSet cohort (Space R / LSP workspace/applyEdit, EXCERPT-1)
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
  Editor.lastCohortBufCommitted' = False
  Editor.lastCohortPeerCommitted' = False
}

// Atomic cohort `:w` (EXCERPT-1): commits BOTH open buffer and unopened peer file
// iff BOTH baselines still hold; otherwise aborts the entire cohort cleanly.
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
    Editor.explicitReloaded' = False

    Editor.observedStamp' = Editor.observedStamp
    Editor.diskStamp' = Editor.diskStamp
    Editor.diskText' = Editor.diskText
    Editor.usedStamps' = Editor.usedStamps + spAfter
    Editor.savePhase' = Idle
    no Editor.saveBaseStamp'
    no Editor.saveTargetNode'
    no Editor.saveText'
    no Editor.saveForced'
    Editor.externalDrifted' = Editor.externalDrifted

    Editor.liveTickets' = Editor.liveTickets
    Editor.appliedTickets' = Editor.appliedTickets
    Editor.staleTickets' = Editor.staleTickets + Editor.liveTickets

    Editor.peerObservedStamp' = spAfter
    Editor.peerDiskStamp' = spAfter
    Editor.peerDiskText' = p.newPeerContent
    no Editor.pendingCohort'
    Editor.lastCohortBufCommitted' = True
    Editor.lastCohortPeerCommitted' = True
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
    Editor.lastCohortBufCommitted' = False
    Editor.lastCohortPeerCommitted' = False
  }
}

pred stutter {
  unchangedTree
  unchangedDiskAndSave
  unchangedAsync
  unchangedPeerAndCohort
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
    or abortCohortOnConflict
    or stutter
  )
}

// ===========================================================================
// Positive Witness (`expect 1` -> SAT)
// ===========================================================================

pred HappyPath {
  eventually (
    // Forked undo tree (at least two children under root) + applied async edit + clean save
    #{ n: Editor.nodes | Editor.parent[n] = Editor.root } >= 2
    and some Editor.appliedTickets
    and not isDirty
  )
}

run HappyPath for 3 but 4 HistNode, 5 Rev, 5 DiskStamp, 7 steps expect 1

// ===========================================================================
// Five Core Safety Assertions (`expect 0` -> UNSAT, zero counterexamples)
// ===========================================================================

// E1a: Undo/Redo history is always a well-formed rooted acyclic tree, and
// editing after undo never deletes prior branches unless an explicit reload occurs.
assert E1_HistoryTreeWellFormedAndLossless {
  always (
    Editor.root in Editor.nodes
    and Editor.curNode in Editor.nodes
    and no Editor.parent[Editor.root]
    and (all n: Editor.nodes - Editor.root |
          one Editor.parent[n] and Editor.root in n.^(Editor.parent))
    and no (iden & ^(Editor.parent))
    and (all n: Editor.nodes |
          some Editor.lastChild[n] implies (
            Editor.lastChild[n] in Editor.nodes
            and Editor.parent[Editor.lastChild[n]] = n
          ))
    and (Editor.explicitReloaded' = False implies Editor.epochNodes in Editor.nodes')
  )
}

// E2a: A non-forced `:w` commit can NEVER succeed when diskStamp has drifted
// away from saveBaseStamp (`FS-6`: zero silent clobber of external agent/git writes).
assert E2_NonForcedSaveRefusesMovedDisk {
  always (
    (Editor.savePhase = InFlight and Editor.saveForced = False and Editor.diskStamp != Editor.saveBaseStamp)
    implies not (some s: DiskStamp | commitSaveSuccess[s])
  )
}

// E2b: Neither external writes nor watcher auto-reloads can ever wipe out dirty
// unsaved user edits; while `isDirty` holds, `autoWatcherReload` is forbidden (`D-063`).
assert E2_DirtyEditsNeverSilentlyLost {
  always (
    isDirty implies not (some n: HistNode | autoWatcherReload[n])
  )
}

// E2c: While an earlier store outcome is `Unconfirmed`, no new save or cohort write
// may start or overwrite the file until `verify` settles (`FS-10`).
assert E2_NoBeginOrCommitWhileUnconfirmed {
  always (
    Editor.savePhase = Unconfirmed implies (
      not (some f: Bool | beginSave[f])
      and not (some s: DiskStamp | commitSaveSuccess[s])
      and not (some n: HistNode, sp: DiskStamp | commitCohort[n, sp])
    )
  )
}

// E3a: Stale async LSP / formatter tickets (invalidated by ANY intermediate edit,
// undo, redo, or reload — including edit-then-undo ABA back to the original HistNode!)
// are NEVER applied (`SCHED-2`, `EDIT-4`, `FMT-1`).
assert E3_StaleAsyncOracleNeverApplied {
  always no (Editor.appliedTickets & Editor.staleTickets)
}

// E3b: Multi-file ExcerptSet cohort commit is strictly all-or-nothing (`EXCERPT-1`):
// buffer and peer file never partially commit without the other.
assert E3_CohortCommitAllOrNothing {
  always (Editor.lastCohortBufCommitted = Editor.lastCohortPeerCommitted)
}

check E1_HistoryTreeWellFormedAndLossless for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 6 steps expect 0
check E2_NonForcedSaveRefusesMovedDisk for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 6 steps expect 0
check E2_DirtyEditsNeverSilentlyLost for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 6 steps expect 0
check E2_NoBeginOrCommitWhileUnconfirmed for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 6 steps expect 0
check E3_StaleAsyncOracleNeverApplied for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 6 steps expect 0
check E3_CohortCommitAllOrNothing for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 6 steps expect 0

// ===========================================================================
// Four Non-Vacuity & Bug-Catching Mutants (`expect 1` -> SAT counterexamples!)
// ===========================================================================

// Mutant 1 (ABA Stale-Node Trap): Suppose an async LSP/formatter checked
// `t.baseNode = Editor.curNode` instead of monotonic `t.baseRev = Editor.bufRev`.
// Can a ticket become stale via `userEdit` + `undoStep` and STILL see
// `t.baseNode = Editor.curNode`? YES — SAT counterexample proves why monotonic
// BufferRevision (advancing even on Undo!) is mathematically necessary!
assert Mutant_ABA_NodeCheckMissesEditThenUndo {
  always (
    all t: Editor.liveTickets & Editor.staleTickets |
      t.baseNode != Editor.curNode
  )
}

// Mutant 2 (Concurrent Agent Race): Proves an external writer (haft / git / fmt)
// CAN mutate the file while the buffer is dirty AND a save is InFlight, forcing a
// conflict refusal that would silently clobber external work without FS-6!
assert Mutant_ExternalWriteNeverRacesInFlightSave {
  always not (
    Editor.savePhase = InFlight
    and Editor.saveForced = False
    and Editor.diskStamp != Editor.saveBaseStamp
  )
}

// Mutant 3 (Unconfirmed Transport Drop): Proves `Unconfirmed` save outcomes are
// reachable on dirty buffers under transport/SSH drop.
assert Mutant_SaveNeverBecomesUnconfirmed {
  always (Editor.savePhase != Unconfirmed)
}

// Mutant 4 (Peer Drift Aborts Multi-File Cohort): Proves a staged multi-file
// ExcerptSet cohort CAN encounter external peer-file drift before `:w` and must abort!
assert Mutant_StagedCohortNeverAbortsOnPeerDrift {
  always not (
    some p: Editor.pendingCohort |
      p.bufBaseRev = Editor.bufRev and p.peerBaseStamp != Editor.peerDiskStamp
  )
}

check Mutant_ABA_NodeCheckMissesEditThenUndo for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 6 steps expect 1
check Mutant_ExternalWriteNeverRacesInFlightSave for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 6 steps expect 1
check Mutant_SaveNeverBecomesUnconfirmed for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 6 steps expect 1
check Mutant_StagedCohortNeverAbortsOnPeerDrift for 3 but 4 HistNode, 5 Rev, 4 DiskStamp, 6 steps expect 1

// ===========================================================================
// Substrate 4 Static Algebra: Prefix-Free Modal Key Trie & Noremap (`E5`)
// ===========================================================================

sig KeyToken {}
sig ActionId {}
sig KeyNode {
  trieParent: lone KeyNode,
  viaKey: lone KeyToken,
  leafAction: lone ActionId
}
sig UserRemap {
  lhsLeaf: one KeyNode,
  rhsTarget: one ActionId
}

pred hasChild[n: KeyNode] {
  some c: KeyNode | c.trieParent = n
}

pred wellFormedPrefixFreeKeymap[trieRoot: KeyNode] {
  // Root has no parent or incoming key; every non-root node has both
  no trieRoot.trieParent
  no trieRoot.viaKey
  all n: KeyNode - trieRoot | (
    one n.trieParent
    and one n.viaKey
    and trieRoot in n.^trieParent
  )
  no (iden & ^trieParent)
  // Deterministic trie: no two siblings under the same parent share viaKey
  all disj a, b: KeyNode - trieRoot |
    a.trieParent = b.trieParent implies a.viaKey != b.viaKey
  // Prefix-freeness (zero timeout ambiguity): an internal prefix node cannot
  // simultaneously carry a terminal leafAction!
  all n: KeyNode | hasChild[n] implies no n.leafAction
  // Strict `noremap` (KEYS-1): user remaps bind a leaf chord directly to a
  // built-in canonical ActionId, never turning a prefix into an ambiguous node.
  all u: UserRemap | not hasChild[u.lhsLeaf]
}

// E5: In any well-formed prefix-free noremap trie, no reachable node can both
// fire a leaf action immediately AND act as an ancestor of a longer chord.
assert E5_PrefixFreeTrieHasZeroAncestorLeafCollision {
  all r: KeyNode | wellFormedPrefixFreeKeymap[r] implies (
    all leaf, longer: KeyNode |
      (leaf in longer.^trieParent) implies no leaf.leafAction
  )
}

// Mutant 5: Proves non-trivial multi-chord prefix-free tries (depth >= 2,
// >= 2 distinct leaf actions, plus a user noremap binding) ARE satisfiable!
assert Mutant_NoValidMultiChordPrefixFreeTrie {
  not (some r: KeyNode |
    wellFormedPrefixFreeKeymap[r]
    and (some deep: KeyNode | some (deep.trieParent).trieParent and some deep.leafAction)
    and #{ n: KeyNode | some n.leafAction } >= 2
    and some UserRemap
  )
}

check E5_PrefixFreeTrieHasZeroAncestorLeafCollision for 4 but 1 steps expect 0
check Mutant_NoValidMultiChordPrefixFreeTrie for 4 but 1 steps expect 1

