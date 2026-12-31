#!/usr/bin/env python3
"""Soundness & single-line mutant calibration runner for StropEditor.als.

Verifies the Two Non-Negotiable Alloy Soundness Laws live with Alloy 6.2.0:
  1. Base model passes (`HappyPath*` SAT, all 7 `check` assertions UNSAT).
  2. Non-Tautology probe (`A_notrace_and_no_keymap_fact`): deleting `fact trace` and
     `fact KeymapCompilerMechanism` makes EVERY SINGLE ONE of the 7 assertions flip
     from UNSAT to SAT (zero tautological asserts!).
  3. True Single-Mechanism Perturbation Mutants (`m01`..`m22`, covering all Fable `B..P`
     audit mutants PLUS shipped `v0.85.4` `commit.rs` partial-write & `user_keys.rs`
     prefix-collision bugs): every single-mechanism mutation flips its target assertion
     from UNSAT to SAT.
"""
from __future__ import annotations

import concurrent.futures as cf
import json
import os
import pathlib
import subprocess
import sys
import tempfile

ALLOY = pathlib.Path(os.environ.get("ALLOY_BIN", "/home/tarek/.local/bin/alloy"))
MODEL = pathlib.Path(__file__).resolve().parent / "StropEditor.als"

ASSERTIONS = [
    "E1_HistoryTreeWellFormedAndLossless",
    "E2_NonForcedSavePreservesExternalWrites",
    "E2_DirtyAndInFlightProtectedFromWatcher",
    "E2_TransportDropEntersAndHoldsUnconfirmed",
    "E3_StaleAsyncOracleNeverApplied",
    "E3_CohortCommitAtomicAndBaselineChecked",
    "E5_DeterministicZeroTimeoutNoremapDispatch",
]

# (mutant_name, target_assert, scope_pred_or_fact, old_snippet, new_snippet)
MUTANTS: list[tuple[str, str, str, str, str]] = [
    # --- E1 Undo/Redo History Tree & Monotonic Revision ---
    (
        "m01_F_linear_undo_truncates_branch",
        "E1_HistoryTreeWellFormedAndLossless",
        "pred userEdit",
        "  Editor.nodes' = Editor.nodes + nNew\n  Editor.parent' = Editor.parent + (nNew -> Editor.curNode)\n  Editor.lastChild' = Editor.lastChild ++ (Editor.curNode -> nNew)\n  Editor.nodeText' = Editor.nodeText + (nNew -> cNew)",
        "  Editor.nodes' = (Editor.nodes - Editor.curNode.^(~(Editor.parent))) + nNew\n  Editor.parent' = ((Editor.nodes - Editor.curNode.^(~(Editor.parent))) <: Editor.parent) + (nNew -> Editor.curNode)\n  Editor.lastChild' = ((Editor.nodes - Editor.curNode.^(~(Editor.parent))) <: Editor.lastChild) ++ (Editor.curNode -> nNew)\n  Editor.nodeText' = ((Editor.nodes - Editor.curNode.^(~(Editor.parent))) <: Editor.nodeText) + (nNew -> cNew)",
    ),
    (
        "m02_E_undo_keeps_bufRev_static",
        "E1_HistoryTreeWellFormedAndLossless",
        "pred undoStep",
        "    Editor.bufRev' = Editor.bufRev.next",
        "    Editor.bufRev' = Editor.bufRev",
    ),
    (
        "m03_O_redo_jumps_to_arbitrary_child",
        "E1_HistoryTreeWellFormedAndLossless",
        "pred redoStep",
        "  some c: Editor.lastChild[Editor.curNode] | {",
        "  some c: (Editor.parent).(Editor.curNode) | {",
    ),
    # --- E2a Non-forced Save & Baseline TOCTOU ---
    (
        "m04_K_commit_save_without_baseline_guard",
        "E2_NonForcedSavePreservesExternalWrites",
        "pred commitSaveSuccess",
        "  (Editor.diskStamp = Editor.saveBaseStamp or Editor.saveForced = True)",
        "",
    ),
    (
        "m05_H_begin_save_rebaselines_from_live_disk_toctou",
        "E2_NonForcedSavePreservesExternalWrites",
        "pred beginSave",
        "  Editor.saveBaseStamp' = Editor.observedStamp",
        "  Editor.saveBaseStamp' = Editor.diskStamp",
    ),
    (
        "m06_N_commit_save_marks_curNode_instead_of_target",
        "E2_NonForcedSavePreservesExternalWrites",
        "pred commitSaveSuccess",
        "  Editor.savedNode' = Editor.saveTargetNode",
        "  Editor.savedNode' = Editor.curNode",
    ),
    # --- E2b Dirty & In-Flight Watcher Protection ---
    (
        "m07_G_watcher_reloads_over_dirty_buffer",
        "E2_DirtyAndInFlightProtectedFromWatcher",
        "pred autoWatcherReload",
        "  not isDirty",
        "",
    ),
    (
        "m08_P_watcher_reloads_while_save_inflight",
        "E2_DirtyAndInFlightProtectedFromWatcher",
        "pred autoWatcherReload",
        "  Editor.savePhase = Idle",
        "",
    ),
    # --- E2c Unconfirmed Transport Drop ---
    (
        "m09_I_transport_drop_returns_straight_to_idle",
        "E2_TransportDropEntersAndHoldsUnconfirmed",
        "pred saveDropsUnconfirmed",
        "  Editor.savePhase' = Unconfirmed",
        "  Editor.savePhase' = Idle",
    ),
    (
        "m10_J_begin_save_allowed_while_unconfirmed",
        "E2_TransportDropEntersAndHoldsUnconfirmed",
        "pred beginSave",
        "  Editor.savePhase = Idle",
        "  Editor.savePhase != InFlight",
    ),
    # --- E3a Stale Async Oracle & ABA Revision Trap ---
    (
        "m11_D_deliver_async_without_rev_guard",
        "E3_StaleAsyncOracleNeverApplied",
        "pred deliverAsyncOracle",
        "  t.baseRev = Editor.bufRev",
        "",
    ),
    (
        "m12_D2_deliver_async_checks_baseNode_instead_of_rev_ABA",
        "E3_StaleAsyncOracleNeverApplied",
        "pred deliverAsyncOracle",
        "  t.baseRev = Editor.bufRev",
        "  t.baseNode = Editor.curNode",
    ),
    (
        "m13_E2_undo_rewinds_bufRev_ABA",
        "E3_StaleAsyncOracleNeverApplied",
        "pred undoStep",
        "    some Editor.bufRev.next",
        "    some Editor.bufRev.prev",
    ),
    # --- E3b Multi-File Cohort Atomicity & `v0.85.4` `commit.rs` Bugs ---
    (
        "m14_B_cohort_skips_peer_disk_write",
        "E3_CohortCommitAtomicAndBaselineChecked",
        "pred commitCohort",
        "    Editor.peerDiskText' = p.newPeerContent",
        "    Editor.peerDiskText' = Editor.peerDiskText",
    ),
    (
        "m15_B2_cohort_peer_only_skips_buffer_edit",
        "E3_CohortCommitAtomicAndBaselineChecked",
        "pred commitCohort",
        "    Editor.nodes' = Editor.nodes + nNew\n    Editor.parent' = Editor.parent + (nNew -> Editor.curNode)\n    Editor.lastChild' = Editor.lastChild ++ (Editor.curNode -> nNew)\n    Editor.nodeText' = Editor.nodeText + (nNew -> p.newBufContent)\n    Editor.curNode' = nNew",
        "    Editor.nodes' = Editor.nodes\n    Editor.parent' = Editor.parent\n    Editor.lastChild' = Editor.lastChild\n    Editor.nodeText' = Editor.nodeText\n    Editor.curNode' = Editor.curNode",
    ),
    (
        "m16_C_v0854_commit_rs_force_true_clobbers_peer_drift",
        "E3_CohortCommitAtomicAndBaselineChecked",
        "pred commitCohort",
        "    p.peerBaseStamp = Editor.peerDiskStamp",
        "",
    ),
    (
        "m17_C2_cohort_ignores_buffer_revision_conflict",
        "E3_CohortCommitAtomicAndBaselineChecked",
        "pred commitCohort",
        "    p.bufBaseRev = Editor.bufRev",
        "",
    ),
    (
        "m18_v0854_commit_rs_partial_buffer_write_on_peer_io_fail",
        "E3_CohortCommitAtomicAndBaselineChecked",
        "pred cohortPeerIoFailureRollback",
        "    unchangedTree",
        "    some Editor.bufRev.next\n    Editor.root' = Editor.root\n    Editor.nodes' = Editor.nodes + nUnused\n    Editor.parent' = Editor.parent + (nUnused -> Editor.curNode)\n    Editor.lastChild' = Editor.lastChild ++ (Editor.curNode -> nUnused)\n    Editor.nodeText' = Editor.nodeText + (nUnused -> p.newBufContent)\n    Editor.curNode' = nUnused\n    Editor.savedNode' = Editor.savedNode\n    Editor.bufRev' = Editor.bufRev.next\n    Editor.epochNodes' = Editor.epochNodes + nUnused",
    ),
    # --- E5 Merged Prefix-Free Keymap & `v0.85.4` `user_keys.rs` Bugs ---
    (
        "m19_L_v0854_user_keys_allows_prefix_leaf_collision",
        "E5_DeterministicZeroTimeoutNoremapDispatch",
        "fact KeymapCompilerMechanism",
        "  all n: KeyNode |\n    (some c: KeyNode | n in c.^trieParent and some c.dispatchedAction)\n      implies no n.dispatchedAction",
        "",
    ),
    (
        "m20_L2_drop_deterministic_sibling_viaKey",
        "E5_DeterministicZeroTimeoutNoremapDispatch",
        "fact KeymapCompilerMechanism",
        "  all disj a, b: KeyNode - TrieRoot |\n    (a.trieParent = b.trieParent) implies (a.viaKey != b.viaKey)",
        "",
    ),
    (
        "m21_L3_allow_disconnected_cycle_in_trie",
        "E5_DeterministicZeroTimeoutNoremapDispatch",
        "fact KeymapCompilerMechanism",
        "    one n.viaKey and\n    TrieRoot in n.^trieParent\n  )\n  no (iden & ^trieParent)",
        "    one n.viaKey\n  )",
    ),
    (
        "m22_L4_allow_recursive_remap_target",
        "E5_DeterministicZeroTimeoutNoremapDispatch",
        "fact KeymapCompilerMechanism",
        "  no (KeyNode.userBind & RecursiveRemapToNode)",
        "",
    ),
]


def in_block(src: str, block_header: str, old: str, new: str, label: str) -> str:
    i = src.index(block_header)
    j = src.index("\n}\n", i) + 3
    body = src[i:j]
    cnt = body.count(old)
    if cnt != 1:
        raise RuntimeError(f"[{label}] expected snippet once in `{block_header}`, found {cnt}:\n{old}")
    return src[:i] + body.replace(old, new, 1) + src[j:]


def run_alloy(als_path: pathlib.Path, out_dir: pathlib.Path, cmd_name: str | None = None) -> dict:
    env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
    args = [str(ALLOY), "exec", "-f", "-s", "minisat", "-o", str(out_dir)]
    if cmd_name is not None:
        args.extend(["-c", cmd_name])
    args.append(str(als_path))
    proc = subprocess.run(args, env=env, capture_output=True, text=True)
    receipt = out_dir / "receipt.json"
    if not receipt.exists():
        raise RuntimeError(
            f"Alloy failed without receipt (rc={proc.returncode}):\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        )
    data = json.loads(receipt.read_text())
    data["_rc"] = proc.returncode
    return data


def is_sat(cmd_entry: dict) -> bool:
    return bool(cmd_entry.get("solution"))


def make_no_axioms_probe(src: str) -> str:
    # Delete `fact trace { ... }` and `fact KeymapCompilerMechanism { ... }`
    i1 = src.index("fact trace {")
    j1 = src.index("\n}\n", i1) + 3
    s = src[:i1] + src[j1:]
    i2 = s.index("fact KeymapCompilerMechanism {")
    j2 = s.index("\n}\n", i2) + 3
    return s[:i2] + s[j2:]


def main() -> int:
    src = MODEL.read_text()
    # Fix m13 to replace both `some Editor.bufRev.next` and `Editor.bufRev' = Editor.bufRev.next` in `pred undoStep`
    with tempfile.TemporaryDirectory(prefix="alloy-strop-cal-") as tmp:
        tmp_path = pathlib.Path(tmp)

        print("=== 1. Base model (StropEditor.als) ===", flush=True)
        base_data = run_alloy(MODEL, tmp_path / "base")
        for name, entry in base_data["commands"].items():
            print(f"  {name}: {'SAT' if is_sat(entry) else 'UNSAT'} (expects={entry.get('expects')})", flush=True)
        if base_data["_rc"] != 0:
            print("FAIL: base model did not match all expects!", file=sys.stderr)
            return 1

        print("\n=== 2. Non-tautology probe (A_notrace_and_no_keymap_fact) ===", flush=True)
        probe_als = tmp_path / "no_axioms.als"
        probe_als.write_text(make_no_axioms_probe(src))
        for inv in ASSERTIONS:
            res = run_alloy(probe_als, tmp_path / f"probe_{inv}", inv)
            sat = is_sat(res["commands"][inv])
            print(f"  no_axioms :: {inv}: {'SAT (non-tautological)' if sat else 'UNSAT (TAUTOLOGY!)'}", flush=True)
            if not sat:
                print(f"FAIL: {inv} is tautological!", file=sys.stderr)
                return 1

        print("\n=== 3. True single-mechanism perturbation mutants (m01..m22) ===", flush=True)
        jobs: list[tuple[str, str, pathlib.Path, pathlib.Path]] = []
        for mname, target, header, old, new in MUTANTS:
            if mname == "m13_E2_undo_rewinds_bufRev_ABA":
                msrc = in_block(
                    in_block(src, header, "    some Editor.bufRev.next", "    some Editor.bufRev.prev", mname),
                    header,
                    "    Editor.bufRev' = Editor.bufRev.next",
                    "    Editor.bufRev' = Editor.bufRev.prev",
                    mname,
                )
            else:
                msrc = in_block(src, header, old, new, mname)
            mals = tmp_path / f"{mname}.als"
            mals.write_text(msrc)
            jobs.append((mname, target, mals, tmp_path / f"out_{mname}"))

        def exec_job(job: tuple[str, str, pathlib.Path, pathlib.Path]) -> tuple[str, str, bool]:
            mname, target, mals, out_dir = job
            res = run_alloy(mals, out_dir, target)
            return mname, target, is_sat(res["commands"][target])

        failed = False
        with cf.ThreadPoolExecutor(max_workers=6) as pool:
            for mname, target, sat in pool.map(exec_job, jobs):
                print(f"  {mname} -> {target}: {'SAT (killed)' if sat else 'UNSAT (SURVIVED!)'}", flush=True)
                if not sat:
                    failed = True
        if failed:
            print("FAIL: one or more mutants survived!", file=sys.stderr)
            return 1

    print("\nPASS: StropEditor.als verified (base UNSAT, no_axioms all 7 SAT, all 22 mutants killed).", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
